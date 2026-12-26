use crate::core::{Color, Rectangle, Size};
use crate::engine::ClipMask;
use crate::graphics::compositor::{self, Information};
use crate::graphics::damage;
use crate::graphics::error::{self, Error};
use crate::graphics::{self, Shell, Viewport};
#[cfg(windows)]
use crate::window::screen::Screen;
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
        .filter_map(|part| {
            let part = part * scale;
            // Saturates, and so stays inside the window.
            let x = (part.x.floor() as u32).min(size.width);
            let y = (part.y.floor() as u32).min(size.height);
            let right = ((part.x + part.width).ceil() as u32).min(size.width);
            let bottom = ((part.y + part.height).ceil() as u32).min(size.height);
            (right > x && bottom > y).then(|| Rectangle {
                x,
                y,
                width: right - x,
                height: bottom - y,
            })
        })
        .collect()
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
    let mut parts = changed(
        last.as_ref().map(|(layers, color)| (layers.as_slice(), *color)),
        renderer.layers(),
        viewport,
        background_color,
    );

    if last.is_some() {
        parts.extend(surface.screen.exposed(size));
    }

    // Zeroed memory of this size comes from the system, which provides only
    // the pages that are written.
    let mut pixels = Vec::new();
    if !parts.is_empty() {
        pixels = vec![0u32; size.width as usize * size.height as usize];
        renderer.draw(
            &mut tiny_skia::PixmapMut::from_bytes(
                bytemuck::cast_slice_mut(&mut pixels),
                size.width,
                size.height,
            )
            .expect("Create pixel map"),
            &mut ClipMask::new(size.width, size.height)
                .expect("Create clip mask"),
            viewport,
            &parts,
            background_color,
        );
    }

    log::info!(target: "startup", "software drawn");
    on_pre_present();
    if parts.is_empty() {
        surface.shown = last;
    } else if surface.screen.show(&pixels, size.width, &parts) {
        surface.shown = Some((renderer.layers().to_vec(), background_color));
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

    let parts = changed(
        last_layers.map(|last| (last.as_slice(), surface.background_color)),
        renderer.layers(),
        viewport,
        background_color,
    );

    if parts.is_empty()
        && let Some(last_layers) = last_layers
    {
        surface.layer_stack.push_front(last_layers.clone());
    } else {
        surface.layer_stack.push_front(renderer.layers().to_vec());
        surface.background_color = background_color;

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
                // A clipped shape is rounded by another path of tiny-skia, up
                // to two shades apart.
                let wrong = window.iter().zip(&whole).position(|(a, b)| {
                    let (a, b) = (a.to_ne_bytes(), b.to_ne_bytes());
                    a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 2)
                });
                assert_eq!(
                    wrong.map(|at| (at as u32 % SIZE.width, at as u32 / SIZE.width)),
                    None,
                    "frame {turn} at {scale}"
                );
            }
            assert!(smallest < SIZE.width * SIZE.height / 3, "drew too much");
        }
    }
}
