use crate::core::{Color, Rectangle, Size};
use crate::engine::ClipMask;
use crate::graphics::compositor::{self, Information};
use crate::graphics::damage;
use crate::graphics::error::{self, Error};
use crate::graphics::{self, Shell, Viewport};
#[cfg(windows)]
use crate::window::screen::Screen;
use crate::grid;
#[cfg(any(not(windows), test))]
use crate::scroll::Move;
use crate::scroll::Plan;
use crate::{Layer, Renderer, Settings};

#[cfg(not(windows))]
use std::collections::VecDeque;
#[cfg(not(windows))]
use std::num::NonZeroU32;

pub struct Compositor {
    #[cfg(not(windows))]
    context: softbuffer::Context<Box<dyn compositor::Display>>,
    settings: Settings,
}

#[cfg(not(windows))]
pub struct Surface {
    window: softbuffer::Surface<
        Box<dyn compositor::Display>,
        std::sync::Arc<dyn compositor::Window>,
    >,
    capacity: u64,
    clip_mask: ClipMask,
    layer_stack: VecDeque<Vec<Layer>>,
    background_color: Color,
    max_age: u8,
    /// Apochromatic: on macOS only, see [`Kept`].
    kept: Option<Kept>,
}

/// Apochromatic: a copy of the last frame, for where the pixels handed over
/// are gone. On macOS softbuffer gives them away with each frame and starts
/// the next with new ones, so without this all of it would be painted. Takes 4
/// bytes for each pixel of the window.
#[cfg(any(not(windows), test))]
struct Kept {
    pixels: Vec<u32>,
    size: Size<u32>,
    layers: Vec<Layer>,
    background_color: Color,
}

/// Apochromatic: holds no pixels, see [`Screen`].
#[cfg(windows)]
pub struct Surface {
    screen: Screen,
    /// What the window shows, if it shows what was last drawn.
    shown: Option<(Vec<Layer>, Color)>,
}

impl crate::graphics::Compositor for Compositor {
    type Renderer = Renderer;
    type Surface = Surface;

    async fn with_backend(
        settings: graphics::Settings,
        display: impl compositor::Display,
        _compatible_window: impl compositor::Window,
        _shell: Shell,
        backend: Option<&str>,
    ) -> Result<Self, Error> {
        match backend {
            None | Some("tiny-skia") | Some("tiny_skia") => {
                Ok(new(settings.into(), display))
            }
            Some(backend) => Err(Error::GraphicsAdapterNotFound {
                backend: "tiny-skia",
                reason: error::Reason::DidNotMatch {
                    preferred_backend: backend.to_owned(),
                },
            }),
        }
    }

    fn create_renderer(&self) -> Self::Renderer {
        Renderer::new(
            self.settings.default_font,
            self.settings.default_text_size,
        )
    }

    fn create_surface<W: compositor::Window + Clone>(
        &mut self,
        window: W,
        width: u32,
        height: u32,
    ) -> Self::Surface {
        #[cfg(windows)]
        let mut surface = Surface {
            screen: Screen::new(window),
            shown: None,
        };

        #[cfg(not(windows))]
        let window = softbuffer::Surface::new(
            &self.context,
            std::sync::Arc::new(window) as _,
        )
        .expect("Create softbuffer surface for window");

        #[cfg(not(windows))]
        let mut surface = Surface {
            window,
            capacity: 0,
            clip_mask: ClipMask::new(1, 1).expect("Create clip mask"),
            layer_stack: VecDeque::new(),
            background_color: Color::BLACK,
            max_age: 0,
            kept: None,
        };

        if width > 0 && height > 0 {
            self.configure_surface(&mut surface, width, height);
        }

        surface
    }

    #[cfg(windows)]
    fn configure_surface(
        &mut self,
        surface: &mut Self::Surface,
        _width: u32,
        _height: u32,
    ) {
        surface.shown = None;
    }

    #[cfg(not(windows))]
    fn configure_surface(
        &mut self,
        surface: &mut Self::Surface,
        width: u32,
        height: u32,
    ) {
        let w = NonZeroU32::new(width).expect("Non-zero width");
        let h = NonZeroU32::new(height).expect("Non-zero height");
        let area = u64::from(width) * u64::from(height);

        // Apochromatic: softbuffer can keep its largest X11 shared memory
        // segment across resizes. Replace it only after a substantial shrink.
        // Keep the existing surface usable if the new allocation fails.
        if cfg!(target_os = "linux")
            && graphics::render_budget::should_shrink(surface.capacity, area)
            && let Ok(mut smaller) = softbuffer::Surface::new(
                &self.context,
                surface.window.window().clone(),
            )
            && smaller.resize(w, h).is_ok()
        {
            surface.window = smaller;
            surface.capacity = area;
            surface.max_age = 0;
        } else {
            surface.window.resize(w, h).expect("Resize surface");
            surface.capacity = surface.capacity.max(area);
        }

        surface.clip_mask =
            ClipMask::new(width, height).expect("Create clip mask");
        surface.layer_stack.clear();
        surface.kept = None;
    }

    fn information(&self) -> Information {
        Information {
            adapter: String::from("CPU"),
            backend: String::from("tiny-skia"),
        }
    }

    fn present(
        &mut self,
        renderer: &mut Self::Renderer,
        surface: &mut Self::Surface,
        viewport: &Viewport,
        background_color: Color,
        on_pre_present: impl FnOnce(),
    ) -> Result<(), compositor::SurfaceError> {
        present(
            renderer,
            surface,
            viewport,
            background_color,
            on_pre_present,
        )
    }

    fn screenshot(
        &mut self,
        renderer: &mut Self::Renderer,
        viewport: &Viewport,
        background_color: Color,
    ) -> Vec<u8> {
        screenshot(renderer, viewport, background_color)
    }
}

#[cfg(windows)]
pub fn new(
    settings: Settings,
    _display: impl compositor::Display,
) -> Compositor {
    log::info!(target: "startup", "software compositor");
    Compositor { settings }
}

#[cfg(not(windows))]
pub fn new(
    settings: Settings,
    display: impl compositor::Display,
) -> Compositor {
    log::info!(target: "startup", "software compositor");
    let context = softbuffer::Context::new(Box::new(display) as _)
        .expect("Create softbuffer context");

    Compositor { context, settings }
}

/// The parts of a window that changed since it showed `last`, all of it if it
/// shows nothing yet, in whole pixels.
fn changed(
    last: Option<(&[Layer], Color)>,
    layers: &[Layer],
    viewport: &Viewport,
    background_color: Color,
) -> Vec<Rectangle<u32>> {
    let window = Rectangle::with_size(viewport.logical_size());
    let damage = match last {
        Some((last, color)) if color == background_color => damage::diff(
            last,
            layers,
            |layer| vec![layer.bounds],
            Layer::damage,
        ),
        _ => return vec![Rectangle::with_size(viewport.physical_size())],
    };

    let size = viewport.physical_size();
    let scale = viewport.scale_factor();
    damage::group(damage, window)
        .into_iter()
        .filter_map(|part| grid::pixels(part * scale, size))
        .collect()
}

/// Apochromatic: how to get what is drawn now from a window that shows
/// `last`. Pixels of `within`, if there is any, can be moved.
fn plan(
    renderer: &mut Renderer,
    last: Option<(&[Layer], Color)>,
    viewport: &Viewport,
    background_color: Color,
    within: Option<Rectangle<u32>>,
) -> Plan {
    let size = viewport.physical_size();
    let whole = u64::from(size.width) * u64::from(size.height);
    let mut plan = Plan {
        moves: Vec::new(),
        parts: changed(last, renderer.layers(), viewport, background_color),
    };
    // Parts that lie over each other can come to several windows.
    if plan.painted() > whole {
        plan.parts = vec![Rectangle::with_size(size)];
    }
    if let (Some((last, color)), Some(within)) = (last, within)
        && color == background_color
        // Less is painted sooner than it is compared.
        && plan.painted() * 4 > whole
        && let Some(scrolled) = renderer.scrolled(last, viewport, within)
        && scrolled.painted() * 5 < plan.painted() * 4
    {
        return scrolled;
    }
    plan
}

/// Apochromatic: moves pixels of a picture `width` pixels wide, in the order
/// that reads each row before it is written over.
#[cfg(any(not(windows), test))]
fn move_pixels(pixels: &mut [u32], width: u32, moves: &[Move]) {
    let width = width as usize;
    for step in moves {
        let (from, to) = (step.from(), step.to);
        let mut row = |row: u32| {
            let start = (from.y + row) as usize * width + from.x as usize;
            pixels.copy_within(
                start..start + from.width as usize,
                (to.y + row) as usize * width + to.x as usize,
            );
        };
        if step.by.1 > 0 {
            (0..to.height).rev().for_each(&mut row);
        } else {
            (0..to.height).for_each(&mut row);
        }
    }
}

/// Apochromatic: draws a frame into `target`, of which nothing is known, with
/// the help of the last one kept.
#[cfg(any(not(windows), test))]
fn draw_kept(
    kept: &mut Option<Kept>,
    renderer: &mut Renderer,
    clip_mask: &mut ClipMask,
    viewport: &Viewport,
    background_color: Color,
    target: &mut [u32],
) {
    let size = viewport.physical_size();
    let last = kept.take().filter(|last| {
        last.size == size && last.background_color == background_color
    });
    let Plan { moves, parts } = plan(
        renderer,
        last.as_ref()
            .map(|last| (last.layers.as_slice(), last.background_color)),
        viewport,
        background_color,
        Some(Rectangle::with_size(size)),
    );

    let mut pixels = last.map_or_else(
        || vec![0; size.width as usize * size.height as usize],
        |last| last.pixels,
    );
    move_pixels(&mut pixels, size.width, &moves);
    renderer.draw(
        &mut tiny_skia::PixmapMut::from_bytes(
            bytemuck::cast_slice_mut(&mut pixels),
            size.width,
            size.height,
        )
        .expect("Create pixel map"),
        clip_mask,
        viewport,
        &parts,
        background_color,
    );
    target.copy_from_slice(&pixels);

    *kept = Some(Kept {
        pixels,
        size,
        layers: renderer.layers().to_vec(),
        background_color,
    });
}

#[cfg(windows)]
pub fn present(
    renderer: &mut Renderer,
    surface: &mut Surface,
    viewport: &Viewport,
    background_color: Color,
    on_pre_present: impl FnOnce(),
) -> Result<(), compositor::SurfaceError> {
    let size = viewport.physical_size();
    log::info!(target: "startup", "software draws {size:?}");

    let last = surface.shown.take();
    let mut seen = surface.screen.exposed(size);
    let exposed = last.as_ref().and(seen);
    let Plan { moves, mut parts } = plan(
        renderer,
        last.as_ref().map(|(layers, color)| (layers.as_slice(), *color)),
        viewport,
        background_color,
        // What Windows lost cannot be moved elsewhere.
        if exposed.is_none() {
            surface.screen.readable(size)
        } else {
            None
        },
    );
    parts.extend(exposed);

    // Zeroed memory of this size comes from the system, which provides only
    // the pages that are written.
    let mut pixels = Vec::new();
    let mut draw = |pixels: &mut Vec<u32>, parts: &[Rectangle<u32>]| {
        *pixels = vec![0u32; size.width as usize * size.height as usize];
        renderer.draw(
            &mut tiny_skia::PixmapMut::from_bytes(
                bytemuck::cast_slice_mut(pixels),
                size.width,
                size.height,
            )
            .expect("Create pixel map"),
            &mut ClipMask::new(size.width, size.height)
                .expect("Create clip mask"),
            viewport,
            parts,
            background_color,
        );
    };
    if !parts.is_empty() {
        draw(&mut pixels, &parts);
    }

    log::info!(target: "startup", "software drawn");
    on_pre_present();
    if parts.is_empty() && moves.is_empty() {
        surface.shown = last;
    } else {
        let mut shown =
            surface.screen.show(&pixels, size.width, &moves, &parts);
        if !shown && !moves.is_empty() {
            // The window changed meanwhile, and what is in it is not known.
            let whole = [Rectangle::with_size(size)];
            draw(&mut pixels, &whole);
            shown = surface.screen.show(&pixels, size.width, &[], &whole);
        }
        // Another process can move the window during a frame. winit then tells
        // Windows that all is painted, what came into view since included.
        while shown
            && let Some(lost) = surface.screen.exposed(size)
            && seen != Some(lost)
        {
            draw(&mut pixels, &[lost]);
            shown = surface.screen.show(&pixels, size.width, &[], &[lost]);
            seen = Some(lost);
        }
        if shown {
            surface.shown =
                Some((renderer.layers().to_vec(), background_color));
        }
    }
    // Where it failed, the next frame is drawn as a whole.
    log::info!(target: "startup", "presented");
    Ok(())
}

#[cfg(not(windows))]
pub fn present(
    renderer: &mut Renderer,
    surface: &mut Surface,
    viewport: &Viewport,
    background_color: Color,
    on_pre_present: impl FnOnce(),
) -> Result<(), compositor::SurfaceError> {
    let physical_size = viewport.physical_size();
    log::info!(target: "startup", "software draws {physical_size:?}");

    let mut buffer = surface
        .window
        .buffer_mut()
        .map_err(|_| compositor::SurfaceError::Lost)?;

    // Apochromatic: X11 has no age either for its first frame, but later.
    if cfg!(target_os = "macos") && buffer.age() == 0 {
        surface.layer_stack.clear();
        draw_kept(
            &mut surface.kept,
            renderer,
            &mut surface.clip_mask,
            viewport,
            background_color,
            &mut buffer,
        );
        log::info!(target: "startup", "software drawn");
        on_pre_present();
        let done =
            buffer.present().map_err(|_| compositor::SurfaceError::Lost);
        if done.is_err() {
            surface.kept = None;
        }
        log::info!(target: "startup", "presented");
        return done;
    }

    let last_layers = {
        let age = buffer.age();

        surface.max_age = surface.max_age.max(age);
        surface.layer_stack.truncate(surface.max_age as usize);

        if age > 0 {
            surface.layer_stack.get(age as usize - 1)
        } else {
            None
        }
    };

    let Plan { moves, parts } = plan(
        renderer,
        last_layers.map(|last| (last.as_slice(), surface.background_color)),
        viewport,
        background_color,
        Some(Rectangle::with_size(physical_size)),
    );

    if parts.is_empty()
        && moves.is_empty()
        && let Some(last_layers) = last_layers
    {
        surface.layer_stack.push_front(last_layers.clone());
    } else {
        surface.layer_stack.push_front(renderer.layers().to_vec());
        surface.background_color = background_color;
        move_pixels(&mut buffer, physical_size.width, &moves);

        let mut pixels = tiny_skia::PixmapMut::from_bytes(
            bytemuck::cast_slice_mut(&mut buffer),
            physical_size.width,
            physical_size.height,
        )
        .expect("Create pixel map");

        renderer.draw(
            &mut pixels,
            &mut surface.clip_mask,
            viewport,
            &parts,
            background_color,
        );
    }

    log::info!(target: "startup", "software drawn");
    on_pre_present();
    let done = buffer.present().map_err(|_| compositor::SurfaceError::Lost);
    log::info!(target: "startup", "presented");
    done
}

pub fn screenshot(
    renderer: &mut Renderer,
    viewport: &Viewport,
    background_color: Color,
) -> Vec<u8> {
    let size = viewport.physical_size();

    let mut offscreen_buffer: Vec<u32> =
        vec![0; size.width as usize * size.height as usize];

    let mut clip_mask = ClipMask::new(size.width, size.height)
        .expect("Create clip mask");

    renderer.draw(
        &mut tiny_skia::PixmapMut::from_bytes(
            bytemuck::cast_slice_mut(&mut offscreen_buffer),
            size.width,
            size.height,
        )
        .expect("Create offscreen pixel map"),
        &mut clip_mask,
        viewport,
        &[Rectangle::with_size(Size::new(size.width, size.height))],
        background_color,
    );

    offscreen_buffer.iter().fold(
        Vec::with_capacity(offscreen_buffer.len() * 4),
        |mut acc, pixel| {
            const A_MASK: u32 = 0xFF_00_00_00;
            const R_MASK: u32 = 0x00_FF_00_00;
            const G_MASK: u32 = 0x00_00_FF_00;
            const B_MASK: u32 = 0x00_00_00_FF;

            let a = ((A_MASK & pixel) >> 24) as u8;
            let r = ((R_MASK & pixel) >> 16) as u8;
            let g = ((G_MASK & pixel) >> 8) as u8;
            let b = (B_MASK & pixel) as u8;

            acc.extend([r, g, b, a]);
            acc
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::renderer::{Quad, Renderer as _};
    use crate::core::{Background, Border, Font, Pixels, Point, Shadow, Vector};

    const SIZE: Size<u32> = Size::new(420, 300);

    fn frame(renderer: &mut Renderer, viewport: &Viewport, turn: u32) {
        let window = Rectangle::with_size(viewport.logical_size());
        renderer.reset(window);
        let quad = |x: f32, y: f32, size: f32, radius: f32, blur: f32| Quad {
            bounds: Rectangle::new(Point::new(x, y), Size::new(size, size * 0.6)),
            border: Border {
                color: Color::from_rgb8(20, 90, 60),
                width: radius / 4.0,
                radius: radius.into(),
            },
            shadow: Shadow {
                color: Color::BLACK,
                offset: Vector::new(0.0, 2.0),
                blur_radius: blur,
            },
            snap: false,
        };
        let step = turn as f32;
        // One that stays, one that moves over it, and one that lights up.
        renderer.fill_quad(
            quad(20.3, 14.7, 120.0, 8.0, 6.0),
            Background::Color(Color::WHITE),
        );
        renderer.fill_quad(
            quad(5.0 + step * 13.7, 40.0 + step * 3.3, 44.0, 6.0, 0.0),
            Background::Color(Color::from_rgba8(200, 60, 40, 0.5)),
        );
        renderer.with_layer(
            Rectangle::new(Point::new(150.5, 90.25), Size::new(60.0, 41.5)),
            |renderer| {
                let on = if turn.is_multiple_of(3) { 230 } else { 120 };
                renderer.fill_quad(
                    quad(140.0, 95.0, 90.0, 12.0, 0.0),
                    Background::Color(Color::from_rgb8(on, on, 250)),
                );
            },
        );
    }

    fn draw(
        renderer: &mut Renderer,
        viewport: &Viewport,
        parts: &[Rectangle<u32>],
    ) -> Vec<u32> {
        let mut pixels = vec![0; (SIZE.width * SIZE.height) as usize];
        renderer.draw(
            &mut tiny_skia::PixmapMut::from_bytes(
                bytemuck::cast_slice_mut(&mut pixels),
                SIZE.width,
                SIZE.height,
            )
            .unwrap(),
            &mut ClipMask::new(SIZE.width, SIZE.height).unwrap(),
            viewport,
            parts,
            Color::from_rgb8(240, 240, 236),
        );
        pixels
    }

    /// A window keeps what it is given, and here is given only what changed,
    /// from memory that holds nothing of the frames before.
    #[test]
    fn changed_parts_alone_make_up_the_whole_frame() {
        let background = Color::from_rgb8(240, 240, 236);
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let viewport = Viewport::with_physical_size(SIZE, scale);
            let mut renderer = Renderer::new(Font::DEFAULT, Pixels(14.0));
            let mut window = vec![0u32; (SIZE.width * SIZE.height) as usize];
            let mut last: Option<Vec<Layer>> = None;
            let mut smallest = u32::MAX;
            for turn in 0..14 {
                frame(&mut renderer, &viewport, turn);
                let parts = changed(
                    last.as_deref().map(|last| (last, background)),
                    renderer.layers(),
                    &viewport,
                    background,
                );
                let pixels = draw(&mut renderer, &viewport, &parts);
                for part in &parts {
                    for y in part.y..part.y + part.height {
                        let row = (y * SIZE.width + part.x) as usize
                            ..(y * SIZE.width + part.x + part.width) as usize;
                        window[row.clone()].copy_from_slice(&pixels[row]);
                    }
                }
                let area = parts.iter().map(|part| part.width * part.height).sum();
                smallest = smallest.min(area);
                last = Some(renderer.layers().to_vec());

                let whole = draw(&mut renderer, &viewport, &[Rectangle::with_size(SIZE)]);
                let wrong = window.iter().zip(&whole).position(|(a, b)| a != b);
                assert_eq!(
                    wrong.map(|at| (at as u32 % SIZE.width, at as u32 / SIZE.width)),
                    None,
                    "frame {turn} at {scale}"
                );
            }
            assert!(smallest < SIZE.width * SIZE.height / 3, "drew too much");
        }
    }

    const WIDE: Size<u32> = Size::new(900, 640);
    const GROUND: Color = Color::from_rgb8(240, 240, 236);

    struct Random(u64);

    impl Random {
        fn below(&mut self, end: u32) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 33) as u32 % end
        }
    }

    /// Something to scroll, as a sheet or a document is drawn: `x` and `y` are
    /// how far, in logical pixels.
    #[derive(Debug, Clone, Copy, Default)]
    struct View {
        x: f32,
        y: f32,
        /// The row that is lit up.
        lit: i32,
        /// Something that comes and goes over everything.
        menu: bool,
        pages: bool,
    }

    fn plain(x: f32, y: f32, width: f32, height: f32) -> Quad {
        Quad {
            bounds: Rectangle::new(Point::new(x, y), Size::new(width, height)),
            ..Quad::default()
        }
    }

    fn write(
        renderer: &mut Renderer,
        content: String,
        (x, y): (f32, f32),
        align_x: crate::core::text::Alignment,
        clip: Rectangle,
    ) {
        use crate::core::text::{LineHeight, Renderer as _, Shaping, Wrapping};
        renderer.fill_text(
            crate::core::Text {
                content,
                bounds: Size::new(400.0, 20.0),
                size: Pixels(12.5),
                line_height: LineHeight::Absolute(Pixels(15.0)),
                font: Font::DEFAULT,
                align_x,
                align_y: crate::core::alignment::Vertical::Center,
                shaping: Shaping::Basic,
                wrapping: Wrapping::None,
            },
            Point::new(x, y),
            Color::from_rgb8(30, 30, 40),
            clip,
        );
    }

    fn scene(renderer: &mut Renderer, viewport: &Viewport, view: View) {
        let window = Rectangle::with_size(viewport.logical_size());
        renderer.reset(window);
        // A card with round corners that holds it all.
        renderer.fill_quad(
            Quad {
                border: Border {
                    color: Color::from_rgb8(180, 180, 190),
                    width: 1.0,
                    radius: 9.0.into(),
                },
                ..plain(4.0, 4.0, window.width - 8.0, window.height - 8.0)
            },
            Background::Color(Color::from_rgb8(252, 252, 250)),
        );
        let (left, top) = (48.0, 40.0);
        let body = Rectangle::new(
            Point::new(left, top),
            Size::new(window.width - left - 20.0, window.height - top - 30.0),
        );
        if view.pages {
            renderer.with_layer(body, |renderer| pages(renderer, body, view));
        } else {
            sheet(renderer, body, view);
        }
        renderer.with_layer(window, |renderer| {
            // A bar over what moves, with a shadow, and a scrollbar.
            renderer.fill_quad(
                Quad {
                    border: Border::default().rounded(8.0),
                    shadow: Shadow {
                        color: Color::from_rgba8(0, 0, 0, 0.4),
                        offset: Vector::new(0.0, 2.0),
                        blur_radius: 7.0,
                    },
                    ..plain(90.3, 60.7, 150.0, 26.0)
                },
                Background::Color(Color::from_rgba8(250, 250, 255, 0.9)),
            );
            write(
                renderer,
                "Stays".to_owned(),
                (165.3, 73.7),
                crate::core::text::Alignment::Center,
                window,
            );
            renderer.fill_quad(
                Quad {
                    border: Border::default().rounded(3.0),
                    ..plain(
                        body.x + body.width - 9.0,
                        body.y + (view.y / 40.0).rem_euclid(body.height - 60.0),
                        6.0,
                        60.0,
                    )
                },
                Background::Color(Color::from_rgba8(90, 90, 90, 0.5)),
            );
        });
        if view.menu {
            renderer.with_layer(window, |renderer| {
                renderer.fill_quad(
                    Quad {
                        border: Border::default().rounded(6.0),
                        shadow: Shadow {
                            color: Color::BLACK,
                            offset: Vector::new(1.0, 3.0),
                            blur_radius: 9.0,
                        },
                        ..plain(200.0, 150.0, 90.0, 120.0)
                    },
                    Background::Color(Color::WHITE),
                );
            });
        }
    }

    fn sheet(renderer: &mut Renderer, body: Rectangle, view: View) {
        use crate::core::text::Alignment;
        const ROW: f32 = 24.0;
        const COLUMN: f32 = 88.0;
        let line = Background::Color(Color::from_rgb8(214, 214, 220));
        let first = |offset: f32, size: f32| (offset / size).floor() as i32;
        let rows = first(view.y, ROW)..=first(view.y + body.height, ROW);
        let columns = first(view.x, COLUMN)..=first(view.x + body.width, COLUMN);
        let at_y = |row: i32| body.y + row as f32 * ROW - view.y;
        let at_x = |column: i32| body.x + column as f32 * COLUMN - view.x;
        renderer.with_layer(body, |renderer| {
            for column in columns.clone() {
                renderer.fill_quad(
                    plain(at_x(column) + COLUMN - 0.8, body.y, 0.8, body.height),
                    line,
                );
            }
            for row in rows.clone() {
                renderer.fill_quad(
                    plain(body.x, at_y(row) + ROW - 0.8, body.width, 0.8),
                    line,
                );
                for column in columns.clone() {
                    let (x, y) = (at_x(column), at_y(row));
                    let kind = (row * 7 + column * 13).rem_euclid(11);
                    match kind {
                        0 => renderer.fill_quad(
                            plain(x, y, COLUMN, ROW),
                            Background::Color(Color::from_rgb8(255, 236, 190)),
                        ),
                        1 => renderer.fill_quad(
                            Quad {
                                border: Border {
                                    color: Color::from_rgb8(200, 20, 60),
                                    width: 1.3,
                                    radius: 5.0.into(),
                                },
                                ..plain(x + 6.0, y + 5.0, 50.0, 13.0)
                            },
                            Background::Color(Color::from_rgb8(220, 230, 250)),
                        ),
                        2 => continue,
                        _ => {}
                    }
                    let cell = Rectangle::new(
                        Point::new(x, y),
                        Size::new(COLUMN, ROW),
                    );
                    let Some(clip) = cell.intersection(&body) else {
                        continue;
                    };
                    if kind % 2 == 0 {
                        write(
                            renderer,
                            format!("{row}\u{c5}g{column} long enough to cut"),
                            (x + 4.0, y + ROW / 2.0),
                            Alignment::Left,
                            clip,
                        );
                    } else {
                        write(
                            renderer,
                            format!("{}", row * 31 + column),
                            (x + COLUMN - 4.0, y + ROW / 2.0),
                            Alignment::Right,
                            clip,
                        );
                    }
                }
                if row == view.lit {
                    renderer.fill_quad(
                        plain(body.x, at_y(row), body.width, ROW),
                        Background::Color(Color::from_rgba8(60, 90, 220, 0.2)),
                    );
                }
            }
        });
        // Row numbers go up and down only, column names sideways only.
        let numbers = Rectangle::new(
            Point::new(8.0, body.y),
            Size::new(body.x - 8.0, body.height),
        );
        renderer.with_layer(numbers, |renderer| {
            renderer.fill_quad(
                plain(numbers.x, numbers.y, numbers.width, numbers.height),
                Background::Color(Color::from_rgb8(233, 233, 240)),
            );
            for row in rows {
                write(
                    renderer,
                    row.to_string(),
                    (body.x - 4.0, at_y(row) + ROW / 2.0),
                    Alignment::Right,
                    numbers,
                );
            }
        });
        let names = Rectangle::new(
            Point::new(body.x, 14.0),
            Size::new(body.width, body.y - 14.0),
        );
        renderer.with_layer(names, |renderer| {
            renderer.fill_quad(
                plain(names.x, names.y, names.width, names.height),
                Background::Color(Color::from_rgb8(233, 233, 240)),
            );
            for column in columns {
                write(
                    renderer,
                    format!("Column {column}"),
                    (at_x(column) + COLUMN / 2.0, 27.0),
                    Alignment::Center,
                    names,
                );
            }
        });
    }

    fn pages(renderer: &mut Renderer, body: Rectangle, view: View) {
        use crate::core::text::Alignment;
        const PAGE: Size = Size::new(520.0, 380.0);
        const EACH: f32 = PAGE.height + 16.0;
        let first = (view.y / EACH).floor() as i32 - 1;
        for page in first..=first + (body.height / EACH) as i32 + 3 {
            let (x, y) = (
                body.x + 40.0 - view.x,
                body.y + page as f32 * EACH - view.y,
            );
            renderer.fill_quad(
                Quad {
                    shadow: Shadow {
                        color: Color::from_rgba8(0, 0, 0, 0.5),
                        offset: Vector::new(0.0, 2.0),
                        blur_radius: 8.0,
                    },
                    ..plain(x, y, PAGE.width, PAGE.height)
                },
                Background::Color(Color::WHITE),
            );
            #[cfg(feature = "image")]
            crate::core::image::Renderer::draw_image(
                renderer,
                crate::core::Image::new(picture(page)),
                Rectangle::new(Point::new(x + 30.0, y + 120.0), Size::new(200.0, 160.0)),
                body,
            );
            for row in 0..5 {
                write(
                    renderer,
                    format!("Page {page}, line {row}: what it says"),
                    (x + 24.0, y + 30.0 + row as f32 * 15.0),
                    Alignment::Left,
                    body,
                );
            }
        }
    }

    /// The same picture each time a page is asked for.
    #[cfg(feature = "image")]
    fn picture(page: i32) -> crate::core::image::Handle {
        use crate::core::image::Handle;
        use std::cell::RefCell;
        use std::collections::HashMap;
        thread_local! {
            static MADE: RefCell<HashMap<i32, Handle>> = RefCell::default();
        }
        MADE.with_borrow_mut(|made| {
            made.entry(page)
                .or_insert_with(|| {
                    let pixels: Vec<u8> = (0..50 * 40i32)
                        .flat_map(|at| {
                            let shade = |by: i32| (at * by + page * 37) as u8;
                            [shade(3), shade(7), shade(11), 255]
                        })
                        .collect();
                    Handle::from_rgba(50, 40, pixels)
                })
                .clone()
        })
    }

    fn paint(
        renderer: &mut Renderer,
        viewport: &Viewport,
        parts: &[Rectangle<u32>],
        pixels: &mut [u32],
    ) {
        renderer.draw(
            &mut tiny_skia::PixmapMut::from_bytes(
                bytemuck::cast_slice_mut(pixels),
                WIDE.width,
                WIDE.height,
            )
            .unwrap(),
            &mut ClipMask::new(WIDE.width, WIDE.height).unwrap(),
            viewport,
            parts,
            GROUND,
        );
    }

    /// Goes through `views` as a window would, and says for each how many
    /// pixels were painted and whether any were moved.
    fn follow(scale: f32, views: &[View], within: Rectangle<u32>) -> Vec<(u64, bool)> {
        let viewport = Viewport::with_physical_size(WIDE, scale);
        let mut renderer = Renderer::new(Font::DEFAULT, Pixels(14.0));
        let blank = || vec![0u32; (WIDE.width * WIDE.height) as usize];
        // Windows takes the painted parts out of memory that holds nothing
        // else. Elsewhere they are painted over the last frame.
        let (mut window, mut kept) = (blank(), blank());
        // Or each time into pixels that hold anything, from a copy.
        let mut copy: Option<Kept> = None;
        let mut last: Option<Vec<Layer>> = None;
        let mut told = Vec::new();
        for (turn, view) in views.iter().enumerate() {
            scene(&mut renderer, &viewport, *view);
            let plan = plan(
                &mut renderer,
                last.as_deref().map(|last| (last, GROUND)),
                &viewport,
                GROUND,
                Some(within),
            );
            move_pixels(&mut window, WIDE.width, &plan.moves);
            move_pixels(&mut kept, WIDE.width, &plan.moves);
            let mut fresh = blank();
            paint(&mut renderer, &viewport, &plan.parts, &mut fresh);
            paint(&mut renderer, &viewport, &plan.parts, &mut kept);
            for part in &plan.parts {
                for y in part.y..part.y + part.height {
                    let row = (y * WIDE.width + part.x) as usize
                        ..(y * WIDE.width + part.x + part.width) as usize;
                    window[row.clone()].copy_from_slice(&fresh[row]);
                }
            }
            last = Some(renderer.layers().to_vec());
            let mut handed = vec![0x5a5a_5a5a; kept.len()];
            draw_kept(
                &mut copy,
                &mut renderer,
                &mut ClipMask::new(WIDE.width, WIDE.height).unwrap(),
                &viewport,
                GROUND,
                &mut handed,
            );

            let mut whole = blank();
            paint(
                &mut renderer,
                &viewport,
                &[Rectangle::with_size(WIDE)],
                &mut whole,
            );
            for (name, shown) in [("window", &window), ("kept", &kept), ("copy", &handed)] {
                let wrong: Vec<_> = shown
                    .iter()
                    .zip(&whole)
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .map(|(at, (a, b))| {
                        let at = at as u32;
                        (at % WIDE.width, at / WIDE.width, *a, *b)
                    })
                    .collect();
                assert!(
                    wrong.is_empty(),
                    "{name}, frame {turn} at {scale}: {} pixels, {:x?}\n{:?}\n{view:?}\n{plan:?}",
                    wrong.len(),
                    &wrong[..wrong.len().min(8)],
                    turn.checked_sub(1).map(|before| views[before]),
                );
            }
            told.push((plan.painted(), !plan.moves.is_empty()));
        }
        told
    }

    const SCALES: [f32; 6] = [1.0, 1.25, 1.5, 1.75, 2.0, 1.1];

    #[test]
    fn a_scrolled_frame_is_the_last_one_moved_and_what_is_new() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let mut moves = 0;
        for scale in SCALES {
            for pages in [false, true] {
                let mut view = View {
                    pages,
                    ..View::default()
                };
                let mut views = vec![view];
                for _ in 0..12 {
                    // Mostly whole pixels of the screen, as widgets scroll.
                    let far = [3, 40, 90, 700][random.below(4) as usize];
                    let by =
                        |random: &mut Random| random.below(2 * far + 1) as f32 - far as f32;
                    let across = random.below(3);
                    let (mut x, mut y) = (0.0, by(&mut random));
                    if across == 1 {
                        (x, y) = (y, 0.0);
                    } else if across == 2 {
                        x = by(&mut random);
                    }
                    let part = if random.below(8) == 0 { 0.37 } else { 0.0 };
                    view.x = ((view.x * scale).round() + x + part) / scale;
                    view.y = ((view.y * scale).round() + y + part) / scale;
                    if random.below(6) == 0 {
                        view.lit = (view.y / 24.0) as i32 + random.below(12) as i32;
                    }
                    if random.below(9) == 0 {
                        view.menu = !view.menu;
                    }
                    views.push(view);
                }
                let within = if random.below(2) == 0 {
                    Rectangle::with_size(WIDE)
                } else {
                    Rectangle {
                        x: 0,
                        y: 0,
                        width: 640,
                        height: 480,
                    }
                };
                moves += follow(scale, &views, within)
                    .iter()
                    .filter(|(_, moved)| *moved)
                    .count();
            }
        }
        assert!(moves > 70, "only {moves} frames were moved");
    }

    #[test]
    fn a_copy_is_no_use_for_another_size_or_background() {
        let mut renderer = Renderer::new(Font::DEFAULT, Pixels(14.0));
        let mut copy = None;
        let smaller = Size::new(WIDE.width - 60, WIDE.height - 40);
        let red = Color::from_rgb8(200, 0, 0);
        for (size, ground) in [(WIDE, GROUND), (smaller, GROUND), (smaller, red), (WIDE, red)] {
            let viewport = Viewport::with_physical_size(size, 1.25);
            scene(&mut renderer, &viewport, View::default());
            let mut draw = |copy: &mut Option<Kept>| {
                let mut pixels = vec![1; (size.width * size.height) as usize];
                let mut mask = ClipMask::new(size.width, size.height).unwrap();
                draw_kept(copy, &mut renderer, &mut mask, &viewport, ground, &mut pixels);
                pixels
            };
            let shown = draw(&mut copy);
            assert!(shown == draw(&mut None), "{size:?} {ground:?}");
            // Nothing changed, and the pixels are new all the same.
            assert!(shown == draw(&mut copy), "{size:?} {ground:?} again");
        }
    }

    #[test]
    fn a_small_scroll_paints_a_small_share() {
        let whole = u64::from(WIDE.width * WIDE.height);
        for scale in SCALES {
            for pages in [false, true] {
                for (x, y) in [(0.0, 7.0), (0.0, -7.0), (7.0, 0.0), (-7.0, 0.0)] {
                    let views: Vec<_> = (0..5)
                        .map(|turn| View {
                            x: (900.0 + x * turn as f32) / scale * f32::from(!pages)
                                + x * turn as f32 / scale * f32::from(pages),
                            y: (3000.0 + y * turn as f32) / scale,
                            pages,
                            ..View::default()
                        })
                        .collect();
                    let told = follow(scale, &views, Rectangle::with_size(WIDE));
                    for (painted, moved) in &told[1..] {
                        assert!(
                            *moved && painted * 100 < whole * 30,
                            "{scale} {pages} {x} {y}: {told:?} of {whole}"
                        );
                    }
                }
            }
        }
    }
}
