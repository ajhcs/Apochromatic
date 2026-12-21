//! Cache the welcome artwork and its liquid-rust composition across iced redraws.
use std::sync::LazyLock;

use iced::wgpu::{self, util::DeviceExt};
use iced::widget::{image::Handle, shader};
use iced::{Element, Fill, Rectangle, mouse};
use liquid_rust::{Frame, Glass, Material, Rect, Renderer, Scene};

use super::Message;

static ART: LazyLock<Handle> = LazyLock::new(|| {
    let pixels = image::load_from_memory(include_bytes!("../../assets/stream.png"))
        .expect("embedded welcome artwork")
        .into_rgba8();
    Handle::from_rgba(pixels.width(), pixels.height(), pixels.into_raw())
});

pub(super) fn background() -> Handle {
    ART.clone()
}

pub(super) fn backdrop(dark: bool, panes: Vec<Rectangle>) -> Element<'static, Message> {
    shader(Backdrop { dark, panes })
        .width(Fill)
        .height(Fill)
        .into()
}

#[derive(Debug, Clone, PartialEq)]
struct Backdrop {
    dark: bool,
    panes: Vec<Rectangle>,
}

impl shader::Program<Message> for Backdrop {
    type State = ();
    type Primitive = Self;

    fn draw(&self, _: &(), _: mouse::Cursor, _: Rectangle) -> Self {
        self.clone()
    }
}

struct Pipeline(Option<Graphics>);

struct Graphics {
    glass: Renderer,
    crop: wgpu::RenderPipeline,
    display: wgpu::RenderPipeline,
    encode_srgb: bool,
    sampler: wgpu::Sampler,
    source: wgpu::TextureView,
    aspect: f32,
    cached: Option<Composite>,
}

struct Composite {
    layout: Backdrop,
    size: (u32, u32),
    scale: f32,
    output: wgpu::BindGroup,
}

impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = &*ART
        else {
            return Self(None);
        };
        // Iced can use downlevel adapters. Leave the regular image visible there.
        let limits = device.limits();
        if limits.max_storage_buffers_per_shader_stage < 3
            || *width.max(height) > limits.max_texture_dimension_2d
        {
            return Self(None);
        }
        let source = device
            .create_texture_with_data(
                queue,
                &texture((*width, *height), wgpu::TextureFormat::Rgba8UnormSrgb),
                wgpu::util::TextureDataOrder::LayerMajor,
                pixels,
            )
            .create_view(&Default::default());
        let module = device.create_shader_module(wgpu::include_wgsl!("lens.wgsl"));
        let blit = |format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Welcome art"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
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
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self(Some(Graphics {
            // Use sRGB storage even on unorm swapchains. Linear eight-bit
            // intermediates visibly band the dark indigo part of the image.
            glass: Renderer::new(device, wgpu::TextureFormat::Rgba8UnormSrgb),
            crop: blit(wgpu::TextureFormat::Rgba8UnormSrgb),
            display: blit(format),
            encode_srgb: !format.is_srgb(),
            sampler,
            source,
            aspect: *width as f32 / *height as f32,
            cached: None,
        }))
    }
}

fn texture(size: (u32, u32), format: wgpu::TextureFormat) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("Welcome art"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    }
}

impl Graphics {
    fn bind(
        &self,
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        view: &wgpu::TextureView,
        style: [f32; 4],
    ) -> wgpu::BindGroup {
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Welcome crop and shade"),
            contents: style.map(f32::to_ne_bytes).as_flattened(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Welcome blit"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
            ],
        })
    }

    fn paint(
        pipeline: &wgpu::RenderPipeline,
        pass: &mut wgpu::RenderPass<'_>,
        input: &wgpu::BindGroup,
    ) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, input, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl shader::Primitive for Backdrop {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        let Some(gpu) = &mut pipeline.0 else { return };
        let limit = device.limits().max_texture_dimension_2d.min(4096) as f32;
        let scale = viewport
            .scale_factor()
            .min(limit / bounds.width.max(bounds.height));
        let size = (
            (bounds.width * scale).round().max(1.0) as u32,
            (bounds.height * scale).round().max(1.0) as u32,
        );
        if gpu
            .cached
            .as_ref()
            .is_some_and(|c| c.size == size && c.scale == scale && c.layout == *self)
        {
            return;
        }

        let target = || {
            device
                .create_texture(&texture(size, gpu.glass.format()))
                .create_view(&Default::default())
        };
        let content = target();
        let composite = target();
        let ratio = size.0 as f32 / size.1 as f32 / gpu.aspect;
        let style = [
            ratio.min(1.0),
            ratio.recip().min(1.0),
            f32::from(self.dark),
            0.0,
        ];
        let input = gpu.bind(device, &gpu.crop, &gpu.source, style);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Welcome artwork crop"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &content,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations::default(),
                })],
                ..Default::default()
            });
            Graphics::paint(&gpu.crop, &mut pass, &input);
        }

        let mut scene = Scene::new();
        scene.appearance.dark = self.dark;
        scene.appearance.adapt_to_content = false;
        scene.glass_on_glass = false;
        for pane in &self.panes {
            let rect = Rect::new(pane.x, pane.y, pane.width, pane.height);
            scene.add(Glass::new(rect).material(Material {
                specular: 0.55,
                rim: 0.18,
                hairline: 0.14,
                ..Material::clear()
            }));
        }
        // The welcome scene is cached immediately, after materialization.
        scene.physics = false;
        scene.update(0.0);
        let frame = Frame {
            content: &content,
            target: &composite,
            size,
            scale,
            content_changed: true,
        };
        gpu.glass
            .render(device, queue, &mut encoder, &frame, &scene);
        queue.submit([encoder.finish()]);
        gpu.cached = Some(Composite {
            layout: self.clone(),
            size,
            scale,
            // Our intermediates and the glass use linear light. On an
            // unorm swapchain no hardware sRGB conversion happens at presentation.
            output: gpu.bind(
                device,
                &gpu.display,
                &composite,
                [1.0, 1.0, 0.0, f32::from(gpu.encode_srgb)],
            ),
        });
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let Some(gpu) = &pipeline.0
            && let Some(frame) = &gpu.cached
        {
            Graphics::paint(&gpu.display, pass, &frame.output);
        }
        true
    }
}
