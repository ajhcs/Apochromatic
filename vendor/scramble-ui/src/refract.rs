//! A real, GPU-local snapshot of the canvas behind each frosted pane.
//! Stage one blurs only the pane. Stage two samples the completed controls
//! to magnify active glyphs without redrawing text or changing hit targets.
use super::component;
use super::legible::{self, Limits};
use crate::Scheme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Renderer as _, Shell, overlay};
use iced::mouse::{self, Cursor};
use iced::widget::shader;
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector, wgpu};
use iced_wgpu::primitive::Renderer as _;
use liquid_rust::{Frame, Glass, Material, Rect, Renderer, Scene, Shape};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// Whether the GPU cannot give back what was drawn, so bars stay plain.
static UNREADABLE: AtomicBool = AtomicBool::new(false);

mod focus;
pub(crate) use focus::{highlight, in_bar};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Surface {
    Dock,
    Floating,
    Sheet(f32),
}

pub fn sheet<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    radius: f32,
) -> Element<'a, Message> {
    Element::new(Optic {
        content: content.into(),
        effect: Effect::Pane(Surface::Sheet(radius)),
    })
}

/// Apply the interactive lenses to a group that already has a background.
/// No second layer of backdrop blur, even inside a sheet.
pub fn controls<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Optic {
        content: content.into(),
        effect: Effect::Controls,
    })
}

#[derive(Clone, Copy)]
enum Effect {
    Pane(Surface),
    Controls,
    Thumb(f32),
    Hover,
}

/// Lay a lens over an iced switch or slider without replacing its native input.
pub fn thumb<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    fraction: f32,
) -> Element<'a, Message> {
    Element::new(Optic {
        content: content.into(),
        effect: Effect::Thumb(fraction.clamp(0., 1.)),
    })
}

/// A standalone action with its own background, such as a welcome shortcut.
pub fn on_hover<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Optic {
        content: content.into(),
        effect: Effect::Hover,
    })
}

pub(crate) fn bar<'a, Message: 'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    let surface = if component::floating_bars_enabled() {
        Surface::Floating
    } else {
        Surface::Dock
    };
    Element::new(Optic {
        content,
        effect: Effect::Pane(surface),
    })
}

struct Optic<'a, Message> {
    content: Element<'a, Message>,
    effect: Effect,
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Optic<'a, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Edge focus follows the pointer, with no timer running when idle.
        if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }))
            && !matches!(self.effect, Effect::Pane(Surface::Sheet(_)))
            && cursor.is_over(layout.bounds())
        {
            shell.request_redraw();
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let rect = layout.bounds();
        if rect.width < 1.0 || rect.height < 1.0 || !rect.intersects(viewport) {
            return;
        }
        let sheet = matches!(self.effect, Effect::Pane(Surface::Sheet(_)));
        if let Effect::Pane(surface) = self.effect {
            let limits = readable(renderer, theme, surface, rect);
            renderer.with_layer(*viewport, |renderer| {
                if sheet {
                    renderer.draw_primitive(rect, Pass::<true>(surface, limits, OnceLock::new()));
                } else {
                    renderer.draw_primitive(rect, Pass::<false>(surface, limits, OnceLock::new()));
                }
            });
        }
        // A popup reports its own bounds as the viewport. Its shadow can
        // extend past those bounds, while scrolling children still clip to them.
        let ink_clip = if sheet {
            viewport.expand(24.)
        } else {
            *viewport
        };
        let draw = |renderer: &mut iced::Renderer| {
            renderer.with_layer(ink_clip, |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor,
                    viewport,
                );
            });
        };
        match self.effect {
            Effect::Thumb(fraction) => {
                draw(renderer);
                let diameter = rect.height.min(23.).min(rect.width);
                let travel = rect.width - diameter;
                let handle = Rectangle {
                    x: rect.x + fraction * travel,
                    y: rect.center_y() - diameter / 2.,
                    width: diameter,
                    height: diameter,
                };
                focus::cover(
                    renderer,
                    handle,
                    viewport,
                    cursor,
                    theme,
                    if cursor.is_over(rect) { 1. } else { 0.58 },
                );
            }
            Effect::Hover => {
                draw(renderer);
                if cursor.is_over(rect) {
                    focus::cover(renderer, rect, viewport, cursor, theme, 0.8);
                }
            }
            Effect::Pane(Surface::Sheet(_)) => draw(renderer),
            Effect::Controls if in_bar() => draw(renderer),
            _ => focus::record(renderer, rect, viewport, cursor, draw),
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[derive(Debug)]
struct Pass<const SHEET: bool>(Surface, Limits, OnceLock<usize>);

/// Keeps a bar's icons readable over any document: as limits for the blurred
/// backdrop, or, where there is none, with more of the bar's own color.
fn readable(
    renderer: &mut iced::Renderer,
    theme: &Theme,
    surface: Surface,
    rect: Rectangle,
) -> Limits {
    let scheme = Scheme::of(theme);
    let floating = match surface {
        Surface::Dock => false,
        Surface::Floating => true,
        // Nearly opaque already.
        Surface::Sheet(_) => {
            return Limits {
                floor: 0.,
                ceiling: 1.,
            };
        }
    };
    let opacity = component::bar_opacity(floating, scheme.dark);
    if matches!(renderer, iced::Renderer::Secondary(_)) || UNREADABLE.load(Ordering::Relaxed) {
        let radius = if floating { rect.height / 2. } else { 0. };
        renderer.fill_quad(
            renderer::Quad {
                bounds: rect,
                border: iced::Border::default().rounded(radius),
                ..Default::default()
            },
            legible::cover(&scheme, opacity),
        );
    }
    Limits::new(&scheme, opacity)
}

#[derive(Clone, Copy)]
struct Pane {
    rect: Rectangle,
    surface: Surface,
    limits: Limits,
}

struct Pipeline {
    frames: Mutex<Layers>,
}
#[derive(Default)]
struct Layers {
    panes: Vec<Pane>,
    scale: f32,
    gpu: Option<Gpu>,
}
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    bands: Vec<Band>,
}
impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let format = format.add_srgb_suffix();
        let supported =
            format.is_srgb() && device.limits().max_storage_buffers_per_shader_stage >= 3;
        let gpu = supported.then(|| Gpu {
            device: device.clone(),
            queue: queue.clone(),
            format,
            bands: Vec::new(),
        });
        Self {
            frames: Mutex::new(Layers {
                gpu,
                ..Default::default()
            }),
        }
    }
    fn trim(&mut self) {
        self.frames.get_mut().unwrap().panes.clear();
    }
}
impl<const SHEET: bool> shader::Primitive for Pass<SHEET> {
    type Pipeline = Pipeline;
    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        let layers = pipeline.frames.get_mut().unwrap();
        layers.scale = viewport.scale_factor();
        let _ = self.2.set(layers.panes.len());
        layers.panes.push(Pane {
            rect: *bounds,
            surface: self.0,
            limits: self.1,
        });
    }
    fn render(
        &self,
        pipeline: &Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        _clip: &Rectangle<u32>,
    ) {
        let mut layers = pipeline.frames.lock().unwrap();
        let Layers { panes, scale, gpu } = &mut *layers;
        let texture = target.texture();
        let copies = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let gpu = gpu.as_mut().filter(|gpu| {
            texture.usage().contains(copies)
                && texture.format().add_srgb_suffix() == gpu.format
                && texture.sample_count() == 1
        });
        // From the next frame on, bars make up for the missing glass.
        UNREADABLE.store(gpu.is_none(), Ordering::Relaxed);
        let Some(gpu) = gpu.filter(|_| !panes.is_empty()) else {
            return;
        };
        // A menu can be opened atop a sheet. Each surface must capture at
        // its own place in the draw order, after lower controls have painted.
        if SHEET {
            if let Some(&i) = self.2.get()
                && let Some(&pane) = panes.get(i)
            {
                gpu.paint(i, pane, *scale, texture, encoder);
            }
            return;
        }
        // Merge contiguous bars so there is no internal seam. Detached bars
        // have independent small captures, never a whole-window framebuffer.
        if panes.len() > 1 && panes[0].surface == Surface::Dock {
            panes[0].rect = panes
                .iter()
                .skip(1)
                .fold(panes[0].rect, |r, b| r.union(&b.rect));
            panes.truncate(1);
        }
        for (i, pane) in panes.drain(..).enumerate() {
            gpu.paint(i, pane, *scale, texture, encoder);
        }
    }
}
impl Gpu {
    fn paint(
        &mut self,
        i: usize,
        pane: Pane,
        scale: f32,
        texture: &wgpu::Texture,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let Some(region) = Region::new(pane, scale, texture.width(), texture.height()) else {
            return;
        };
        while self.bands.len() <= i {
            self.bands.push(Band::new(&self.device, self.format));
        }
        self.bands[i].paint(&self.device, &self.queue, encoder, texture, region);
    }
}

#[derive(Clone, Copy)]
struct Region {
    origin: wgpu::Origin3d,
    size: wgpu::Extent3d,
    pane: Pane,
    scale: f32,
}
impl Region {
    fn new(pane: Pane, scale: f32, width: u32, height: u32) -> Option<Self> {
        let r = pane.rect;
        let pad = if pane.surface == Surface::Dock {
            0.
        } else {
            16.
        };
        let x = ((r.x - pad) * scale).floor().max(0.) as u32;
        let y = ((r.y - pad) * scale).floor().max(0.) as u32;
        let right = (((r.x + r.width + pad) * scale).ceil() as u32).min(width);
        let bottom = (((r.y + r.height + pad) * scale).ceil() as u32).min(height);
        if x >= right || y >= bottom {
            return None;
        }
        Some(Self {
            origin: wgpu::Origin3d { x, y, z: 0 },
            size: wgpu::Extent3d {
                width: right - x,
                height: bottom - y,
                depth_or_array_layers: 1,
            },
            pane,
            scale,
        })
    }
}
struct Band {
    glass: Renderer,
    buffers: Option<(wgpu::TextureView, wgpu::TextureView)>,
}
impl Band {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self {
            glass: Renderer::new(device, format),
            buffers: None,
        }
    }
    fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        region: Region,
    ) {
        let Region {
            size,
            origin,
            pane,
            scale,
        } = region;
        if self
            .buffers
            .as_ref()
            .is_none_or(|(image, _)| image.texture().size() != size)
        {
            let make = |label| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: self.glass.format(),
                        usage: wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC
                            | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            self.buffers = Some((make("Actual backdrop"), make("Frosted pane")));
        }
        let (content, output) = self.buffers.as_ref().unwrap();
        let surface = wgpu::TexelCopyTextureInfo {
            origin,
            ..target.as_image_copy()
        };
        encoder.copy_texture_to_texture(surface, content.texture().as_image_copy(), size);
        let mut scene = Scene::new();
        scene.physics = false;
        scene.glass_on_glass = false;
        scene.appearance.adapt_to_content = false;
        let r = pane.rect;
        let rect = Rect::new(
            r.x - origin.x as f32 / scale,
            r.y - origin.y as f32 / scale,
            r.width,
            r.height,
        );
        let (shape, frost) = match pane.surface {
            Surface::Sheet(radius) => (Shape::Rounded(radius), 17.0),
            Surface::Floating => (Shape::Capsule, 12.0),
            Surface::Dock => (Shape::Circular(0.), 12.0),
        };
        // Refraction is confined to the small interactive lens. In particular
        // the dock does not reflect or synthesize document content.
        let material = Material {
            frost,
            depth: 1.,
            floor: pane.limits.floor,
            ceiling: pane.limits.ceiling,
            ..Material::identity()
        };
        scene.add(Glass::new(rect).shape(shape).material(material));
        scene.update(0.);
        let frame = Frame {
            content,
            target: output,
            size: (size.width, size.height),
            scale,
            content_changed: true,
        };
        self.glass.render(device, queue, encoder, &frame, &scene);
        encoder.copy_texture_to_texture(output.texture().as_image_copy(), surface, size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pane_captures_only_its_real_pixels_at_fractional_dpi() {
        let pane = Pane {
            rect: Rectangle {
                x: 0.,
                y: 0.,
                width: 1000.,
                height: 104.,
            },
            surface: Surface::Dock,
            limits: Limits {
                floor: 0.,
                ceiling: 1.,
            },
        };
        let crop = Region::new(pane, 1.75, 1750, 1024).unwrap();
        assert_eq!(
            (crop.origin.y, crop.size.height, crop.size.width),
            (0, 182, 1750)
        );
    }
    #[test]
    fn sliding_toolbar_never_copies_outside_surface() {
        let mut pane = Pane {
            rect: Rectangle {
                x: 16.,
                y: -44.,
                width: 600.,
                height: 64.,
            },
            surface: Surface::Floating,
            limits: Limits {
                floor: 0.,
                ceiling: 1.,
            },
        };
        let crop = Region::new(pane, 1.25, 720, 480).unwrap();
        assert_eq!(crop.origin.y, 0);
        assert!(crop.size.width <= 720 && crop.size.height <= 480);
        pane.rect.y = 590.;
        assert!(Region::new(pane, 1., 720, 480).is_none());
    }
}
