//! Capture the finished glyph layer once per bar. No per-button framebuffers.
use iced::advanced::Renderer as _;
use iced::widget::shader;
use iced::{Rectangle, wgpu};
use iced_wgpu::primitive::Renderer as _;
use std::cell::RefCell;
use std::sync::{Mutex, OnceLock};
use wgpu::util::DeviceExt as _;

#[derive(Debug, Clone, Copy)]
struct Lens {
    bounds: Rectangle,
    strength: f32,
    lift: f32,
    dark: bool,
}

thread_local! {
    static ACTIVE:RefCell<Option<Vec<Lens>>>=const{RefCell::new(None)};
}

pub(crate) fn in_bar() -> bool {
    ACTIVE.with_borrow(Option::is_some)
}

fn insert(lenses: &mut Vec<Lens>, lens: Lens) {
    if let Some(other) = lenses
        .iter_mut()
        .find(|other| other.bounds.intersects(&lens.bounds))
    {
        // A composite picker can report an inner and outer hover at once.
        other.strength = other.strength.max(lens.strength);
        other.lift = other.lift.max(lens.lift);
    } else {
        lenses.push(lens);
    }
}

pub(crate) fn highlight(
    renderer: &mut iced::Renderer,
    bounds: Rectangle,
    strength: f32,
    lift: f32,
    dark: bool,
) {
    if strength < 0.01 || bounds.width.min(bounds.height) < 7. {
        return;
    }
    // All lighting, including the shadow and transmitted lower edge, lives
    // within the original button. Two touching hit targets never share ink.
    let bounds = bounds.shrink(0.5);
    let strength = strength.clamp(0., 1.);
    let lift = lift.clamp(0., 1.);
    let face = bounds.shrink(2.6);
    use iced::{Border, Color, Shadow, Vector, advanced::renderer::Quad};
    let software = matches!(renderer, iced::Renderer::Secondary(_));
    // A small physical seat also keeps selection visible without surface copies.
    let radius = face.height.min(face.width) * 0.5;
    let unit = if dark { Color::WHITE } else { Color::BLACK };
    renderer.fill_quad(
        Quad {
            bounds: face,
            border: Border {
                width: 0.85,
                color: Color::WHITE.scale_alpha(strength * if software { 0.78 } else { 0.32 }),
                radius: radius.into(),
            },
            shadow: Shadow {
                color: Color::BLACK.scale_alpha(strength * if dark { 0.36 } else { 0.18 }),
                offset: Vector::new(0., 0.45 + 0.75 * lift),
                blur_radius: 1.55,
            },
            ..Default::default()
        },
        unit.scale_alpha(
            strength
                * if software {
                    0.08
                } else if dark {
                    0.026
                } else {
                    0.018
                },
        ),
    );
    if software {
        return;
    }
    ACTIVE.with_borrow_mut(|slot| {
        if let Some(lenses) = slot {
            insert(
                lenses,
                Lens {
                    bounds,
                    strength,
                    lift,
                    dark,
                },
            );
        }
    });
}

pub(super) fn cover(
    renderer: &mut iced::Renderer,
    rect: Rectangle,
    viewport: &Rectangle,
    cursor: iced::mouse::Cursor,
    theme: &iced::Theme,
    lift: f32,
) {
    if rect.width.min(rect.height) < 8. || !rect.intersects(viewport) {
        return;
    }
    let lens = Lens {
        bounds: rect.shrink(0.5),
        strength: 1.,
        lift,
        dark: crate::Scheme::of(theme).dark,
    };
    composite(renderer, rect, viewport, cursor, vec![lens]);
}

pub(super) fn record(
    renderer: &mut iced::Renderer,
    rect: Rectangle,
    viewport: &Rectangle,
    cursor: iced::mouse::Cursor,
    draw: impl FnOnce(&mut iced::Renderer),
) {
    let parent = ACTIVE.replace(Some(Vec::new()));
    draw(renderer);
    let lenses = ACTIVE.replace(parent).unwrap();
    composite(renderer, rect, viewport, cursor, lenses);
}

fn composite(
    renderer: &mut iced::Renderer,
    rect: Rectangle,
    viewport: &Rectangle,
    cursor: iced::mouse::Cursor,
    lenses: Vec<Lens>,
) {
    if !lenses.is_empty() {
        renderer.with_layer(*viewport, |renderer| {
            renderer.draw_primitive(
                rect,
                Focus {
                    pointer: cursor.position(),
                    lenses,
                    rect,
                    layout: OnceLock::new(),
                },
            )
        });
    }
}

#[derive(Debug)]
struct Focus {
    pointer: Option<iced::Point>,
    lenses: Vec<Lens>,
    rect: Rectangle,
    layout: OnceLock<(Rectangle, f32)>,
}

struct Pipeline {
    device: wgpu::Device,
    pipe: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    scratch: Mutex<Option<(wgpu::Texture, wgpu::BindGroup)>>,
}

impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("focus.wgsl"));
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Toolbar magnifier"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 40,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x2],
                }],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            device: device.clone(),
            pipe,
            sampler,
            scratch: Mutex::new(None),
        }
    }
}
impl shader::Primitive for Focus {
    type Pipeline = Pipeline;
    fn prepare(
        &self,
        _: &mut Pipeline,
        _: &wgpu::Device,
        _: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        let _ = self.layout.set((*bounds, viewport.scale_factor()));
    }
    fn render(
        &self,
        pipeline: &Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip: &Rectangle<u32>,
    ) {
        let texture = target.texture();
        if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) || texture.sample_count() != 1 {
            return;
        }
        let Some(&(rect, scale)) = self.layout.get() else {
            return;
        };
        let x = clip.x.max((rect.x * scale).floor() as u32);
        let y = clip.y.max((rect.y * scale).floor() as u32);
        let right = ((rect.x + rect.width) * scale).ceil() as u32;
        let bottom = ((rect.y + rect.height) * scale).ceil() as u32;
        let width = right
            .min(texture.width())
            .min(clip.x + clip.width)
            .saturating_sub(x);
        let height = bottom
            .min(texture.height())
            .min(clip.y + clip.height)
            .saturating_sub(y);
        if width == 0 || height == 0 {
            return;
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let mut slot = pipeline.scratch.lock().unwrap();
        let device = &pipeline.device;
        if slot.as_ref().is_none_or(|(t, _)| {
            t.width() < width || t.height() < height || t.format() != texture.format()
        }) {
            let mut extent = size;
            if let Some((old, _)) = slot.as_ref() {
                extent.width = width.max(old.width());
                extent.height = height.max(old.height());
            }
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Toolbar snapshot"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: texture.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Magnifier source"),
                layout: &pipeline.pipe.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                    },
                ],
            });
            *slot = Some((tex, bind));
        }
        let (scratch, bind) = slot.as_ref().unwrap();
        let origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                origin,
                ..texture.as_image_copy()
            },
            scratch.as_image_copy(),
            size,
        );
        let mut data = Vec::with_capacity(40 * self.lenses.len());
        let mut regions = Vec::with_capacity(self.lenses.len());
        for lens in &self.lenses {
            let b = lens.bounds;
            let left = (b.x + rect.x - self.rect.x) * scale;
            let top = (b.y + rect.y - self.rect.y) * scale;
            let w = b.width * scale;
            let h = b.height * scale;
            // A toolbar entering from off screen may be partially clipped.
            if left < x as f32
                || top < y as f32
                || left + w > (x + width) as f32
                || top + h > (y + height) as f32
            {
                continue;
            }
            regions.push((left, top, w, h));
            let [view_x, view_y] = viewpoint(b, self.pointer);
            for v in [
                left - x as f32,
                top - y as f32,
                w,
                h,
                lens.strength,
                u8::from(lens.dark) as f32,
                scale,
                lens.lift,
                view_x,
                view_y,
            ] {
                data.extend(v.to_ne_bytes());
            }
        }
        if data.is_empty() {
            return;
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Magnifier geometry"),
            contents: &data,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Magnify controls"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline.pipe);
        pass.set_bind_group(0, bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.set_scissor_rect(x, y, width, height);
        for (i, (left, top, w, h)) in regions.into_iter().enumerate() {
            pass.set_viewport(left, top, w, h, 0., 1.);
            pass.draw(0..3, i as u32..i as u32 + 1);
        }
    }
}

/// A slight shift in the view direction changes the edge focus without
/// moving the content. Taper it at the hit boundary for a smooth exit.
fn viewpoint(bounds: Rectangle, pointer: Option<iced::Point>) -> [f32; 2] {
    let Some(p) = pointer.filter(|p| bounds.contains(*p)) else {
        return [0.; 2];
    };
    let x = (p.x - bounds.center_x()) * 2. / bounds.width;
    let y = (p.y - bounds.center_y()) * 2. / bounds.height;
    let t = ((1. - x.abs().max(y.abs())) * 4.).clamp(0., 1.);
    let fade = t * t * (3. - 2. * t);
    [x * fade, y * fade]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn light_motion_is_local_and_eases_out_at_the_edge() {
        use iced::Point;
        let b = Rectangle {
            x: 240.,
            y: 0.,
            width: 40.,
            height: 40.,
        };
        assert_eq!(viewpoint(b, None), [0.; 2]);
        assert_eq!(viewpoint(b, Some(Point::new(220., 20.))), [0.; 2]);
        assert_eq!(viewpoint(b, Some(Point::new(240., 20.))), [0.; 2]);
        assert_eq!(viewpoint(b, Some(Point::new(270., 20.))), [0.5, 0.]);
    }
    #[test]
    fn adjacent_lenses_have_a_gap_and_nested_states_draw_once() {
        let mut lenses = vec![];
        for (x, strength) in [(0., 0.4), (40., 1.), (0., 1.)] {
            let bounds = Rectangle {
                x,
                y: 0.,
                width: 40.,
                height: 40.,
            }
            .shrink(0.5);
            insert(
                &mut lenses,
                Lens {
                    bounds,
                    strength,
                    lift: 1.,
                    dark: false,
                },
            );
        }
        assert_eq!(lenses.len(), 2);
        assert_eq!(lenses[0].strength, 1.);
        assert_eq!(
            lenses[1].bounds.x - lenses[0].bounds.x - lenses[0].bounds.width,
            1.
        );
    }
}
