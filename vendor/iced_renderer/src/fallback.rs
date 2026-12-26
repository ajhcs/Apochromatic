//! Compose existing renderers and create type-safe fallback strategies.
use crate::core::image;
use crate::core::renderer;
use crate::core::svg;
use crate::core::{
    self, Background, Color, Font, Image, Pixels, Point, Rectangle, Size, Svg,
    Transformation,
};
use crate::graphics::compositor;
use crate::graphics::mesh;
use crate::graphics::render_budget::{Demand, Pace};
use crate::graphics::text;
use crate::graphics::{self, Shell};
use crate::warming::{self, Gpu, Held, Moving, Pictures, SharedWindow, Start};

use std::borrow::Cow;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Instant;

/// A renderer `A` with a fallback strategy `B`.
///
/// This type can be used to easily compose existing renderers and
/// create custom, type-safe fallback strategies.
#[derive(Debug)]
pub enum Renderer<A, B> {
    /// The primary rendering option.
    Primary(A),
    /// The secondary (or fallback) rendering option.
    Secondary(Software<A, B>),
}

/// Apochromatic: the secondary renderer, with what a window needs to move over to
/// the primary one while that is still possible.
#[derive(Debug)]
pub struct Software<A, B> {
    renderer: B,
    pictures: Option<Pictures>,
    moving: Option<Box<Moving<A>>>,
    wants_primary: bool,
    scrolls: bool,
    demand: Demand,
    pace: Pace,
    refresh: warming::Refresh,
    /// Counts this window as a user of the primary compositor.
    waiting: Option<Arc<()>>,
}

impl<A, B> Renderer<A, B> {
    /// Apochromatic: this frame is eligible for hardware acceleration.
    /// Only sustained software painting costs trigger a handoff, or a single
    /// slow frame while the user `scrolls` or zooms.
    pub fn want_primary(&mut self, scrolls: bool) {
        if let Self::Secondary(software) = self {
            software.wants_primary = true;
            software.scrolls = scrolls;
        }
    }
}

impl<A, B> Software<A, B> {
    fn new(renderer: B, may_move: bool) -> Self {
        Self {
            renderer,
            pictures: may_move.then(Pictures::default),
            moving: None,
            wants_primary: false,
            scrolls: false,
            demand: Demand::default(),
            pace: Pace::default(),
            refresh: warming::Refresh::default(),
            waiting: None,
        }
    }
}

impl<A, B> Deref for Software<A, B> {
    type Target = B;

    fn deref(&self) -> &B {
        &self.renderer
    }
}

impl<A, B> DerefMut for Software<A, B> {
    fn deref_mut(&mut self) -> &mut B {
        &mut self.renderer
    }
}

macro_rules! delegate {
    ($renderer:expr, $name:ident, $body:expr) => {
        match $renderer {
            Self::Primary($name) => $body,
            Self::Secondary($name) => $body,
        }
    };
}

impl<A, B> core::Renderer for Renderer<A, B>
where
    A: core::Renderer,
    B: core::Renderer,
{
    fn fill_quad(
        &mut self,
        quad: renderer::Quad,
        background: impl Into<Background>,
    ) {
        delegate!(self, renderer, renderer.fill_quad(quad, background.into()));
    }

    fn reset(&mut self, new_bounds: Rectangle) {
        if let Self::Secondary(software) = self
            && let Some(pictures) = &mut software.pictures
        {
            software.wants_primary = false;
            software.scrolls = false;
            pictures.reset();
        }
        delegate!(self, renderer, renderer.reset(new_bounds));
    }

    fn start_layer(&mut self, bounds: Rectangle) {
        delegate!(self, renderer, renderer.start_layer(bounds));
    }

    fn end_layer(&mut self) {
        delegate!(self, renderer, renderer.end_layer());
    }

    fn start_transformation(&mut self, transformation: Transformation) {
        delegate!(
            self,
            renderer,
            renderer.start_transformation(transformation)
        );
    }

    fn end_transformation(&mut self) {
        delegate!(self, renderer, renderer.end_transformation());
    }

    fn allocate_image(
        &mut self,
        handle: &image::Handle,
        callback: impl FnOnce(Result<image::Allocation, image::Error>)
        + Send
        + 'static,
    ) {
        match self {
            Self::Primary(renderer) => {
                renderer.allocate_image(handle, callback);
            }
            Self::Secondary(software) => {
                let pictures = software.pictures.clone();
                software.allocate_image(handle, move |allocation| {
                    if let (Some(pictures), Ok(allocation)) =
                        (pictures, &allocation)
                    {
                        pictures.hold(allocation);
                    }
                    callback(allocation);
                });
            }
        }
    }
}

impl<A, B> core::text::Renderer for Renderer<A, B>
where
    A: core::text::Renderer,
    B: core::text::Renderer<
            Font = A::Font,
            Paragraph = A::Paragraph,
            Editor = A::Editor,
        >,
{
    type Font = A::Font;
    type Paragraph = A::Paragraph;
    type Editor = A::Editor;

    const ICON_FONT: Self::Font = A::ICON_FONT;
    const CHECKMARK_ICON: char = A::CHECKMARK_ICON;
    const ARROW_DOWN_ICON: char = A::ARROW_DOWN_ICON;
    const SCROLL_UP_ICON: char = A::SCROLL_UP_ICON;
    const SCROLL_DOWN_ICON: char = A::SCROLL_DOWN_ICON;
    const SCROLL_LEFT_ICON: char = A::SCROLL_LEFT_ICON;
    const SCROLL_RIGHT_ICON: char = A::SCROLL_RIGHT_ICON;
    const ICED_LOGO: char = A::ICED_LOGO;

    fn default_font(&self) -> Self::Font {
        delegate!(self, renderer, renderer.default_font())
    }

    fn default_size(&self) -> core::Pixels {
        delegate!(self, renderer, renderer.default_size())
    }

    fn fill_paragraph(
        &mut self,
        text: &Self::Paragraph,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
    ) {
        delegate!(
            self,
            renderer,
            renderer.fill_paragraph(text, position, color, clip_bounds)
        );
    }

    fn fill_editor(
        &mut self,
        editor: &Self::Editor,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
    ) {
        delegate!(
            self,
            renderer,
            renderer.fill_editor(editor, position, color, clip_bounds)
        );
    }

    fn fill_text(
        &mut self,
        text: core::Text<String, Self::Font>,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
    ) {
        delegate!(
            self,
            renderer,
            renderer.fill_text(text, position, color, clip_bounds)
        );
    }
}

impl<A, B> text::Renderer for Renderer<A, B>
where
    A: text::Renderer,
    B: text::Renderer,
{
    fn fill_raw(&mut self, raw: text::Raw) {
        delegate!(self, renderer, renderer.fill_raw(raw));
    }
}

impl<A, B> image::Renderer for Renderer<A, B>
where
    A: image::Renderer<Handle = image::Handle>,
    B: image::Renderer<Handle = image::Handle>,
{
    type Handle = image::Handle;

    fn load_image(
        &self,
        handle: &Self::Handle,
    ) -> Result<image::Allocation, image::Error> {
        match self {
            Self::Primary(renderer) => renderer.load_image(handle),
            Self::Secondary(software) => {
                let allocation = software.load_image(handle)?;
                if let Some(pictures) = &software.pictures {
                    pictures.hold(&allocation);
                }
                Ok(allocation)
            }
        }
    }

    fn measure_image(&self, handle: &Self::Handle) -> Option<Size<u32>> {
        delegate!(self, renderer, renderer.measure_image(handle))
    }

    fn draw_image(
        &mut self,
        image: Image<Self::Handle>,
        bounds: Rectangle,
        clip_bounds: Rectangle,
    ) {
        if let Self::Secondary(software) = self
            && let Some(pictures) = &mut software.pictures
        {
            pictures.draw(&image.handle);
        }
        delegate!(
            self,
            renderer,
            renderer.draw_image(image, bounds, clip_bounds)
        );
    }
}

impl<A, B> svg::Renderer for Renderer<A, B>
where
    A: svg::Renderer,
    B: svg::Renderer,
{
    fn measure_svg(&self, handle: &svg::Handle) -> Size<u32> {
        delegate!(self, renderer, renderer.measure_svg(handle))
    }

    fn draw_svg(
        &mut self,
        svg: Svg,
        bounds: Rectangle,
        clip_bounds: Rectangle,
    ) {
        delegate!(self, renderer, renderer.draw_svg(svg, bounds, clip_bounds));
    }
}

impl<A, B> mesh::Renderer for Renderer<A, B>
where
    A: mesh::Renderer,
    B: mesh::Renderer,
{
    fn draw_mesh(&mut self, mesh: graphics::Mesh) {
        delegate!(self, renderer, renderer.draw_mesh(mesh));
    }

    fn draw_mesh_cache(&mut self, cache: mesh::Cache) {
        delegate!(self, renderer, renderer.draw_mesh_cache(cache));
    }
}

/// A compositor `A` with a fallback strategy `B`.
///
/// It works analogously to [`Renderer`].
#[derive(Debug)]
pub enum Compositor<A, B>
where
    A: graphics::Compositor,
    B: graphics::Compositor,
{
    /// The primary compositing option.
    Primary(A),
    /// The secondary (or fallback) compositing option.
    Secondary(B),
    /// Apochromatic: the secondary option draws every window until it has moved
    /// over to the primary one, which only those do that want it.
    Paired(B, Pair<A>),
}

/// Apochromatic: the primary compositor beside the secondary one.
#[derive(Debug)]
pub struct Pair<A> {
    gpu: Gpu<A>,
    start: Start<A>,
    held: Vec<Held>,
    /// Shared with each surface the primary compositor made, and each window
    /// about to get one.
    in_use: Arc<()>,
}

impl<A: graphics::Compositor> Pair<A> {
    fn has_windows(&self) -> bool {
        Arc::strong_count(&self.in_use) > 1
    }
}

/// A surface `A` with a fallback strategy `B`.
///
/// It works analogously to [`Renderer`].
pub enum Surface<A, B> {
    /// The primary surface option.
    /// Apochromatic: with what counts the surfaces, if they are counted.
    Primary(A, Option<Arc<()>>),
    /// The secondary (or fallback) surface option.
    Secondary(B, SharedWindow),
}

impl<A, B> fmt::Debug for Surface<A, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Primary(..) => "Primary",
            Self::Secondary(..) => "Secondary",
        })
    }
}

impl<A, B> Compositor<A, B>
where
    A: graphics::Compositor + Send + 'static,
    A::Renderer: image::Renderer<Handle = image::Handle>,
    B: graphics::Compositor,
{
    /// Apochromatic: draws with `B`, and makes `A` once a window wants it.
    async fn paired(
        settings: graphics::Settings,
        display: impl compositor::Display + Clone,
        window: impl compositor::Window + Clone,
        shell: Shell,
    ) -> Option<Self> {
        if !warming::is_possible(window.clone()) {
            return None;
        }
        let start = Start::new(settings, display.clone(), shell.clone());
        let gpu = Gpu::Asleep(None);
        let secondary =
            B::with_backend(settings, display, window, shell, None).await;
        let pair = Pair {
            gpu,
            start,
            held: Vec::new(),
            in_use: Arc::new(()),
        };
        Some(Self::Paired(secondary.ok()?, pair))
    }
}

/// Apochromatic: moves a window over to the primary renderer when that holds all
/// the window's pictures, and says whether it did.
fn move_over<A>(
    primary: &mut A,
    renderer: &mut Renderer<A::Renderer, impl Sized>,
    surface: &mut Surface<A::Surface, impl Sized>,
    held: &mut Vec<Held>,
    in_use: &Arc<()>,
) -> bool
where
    A: graphics::Compositor,
    A::Renderer: image::Renderer<Handle = image::Handle>,
{
    let (Renderer::Secondary(software), Surface::Secondary(_, window)) =
        (&mut *renderer, &*surface)
    else {
        return false;
    };
    let Some(pictures) = &software.pictures else {
        return false;
    };
    let moving = software.moving.get_or_insert_with(|| {
        Box::new(Moving::new(primary.create_renderer(), pictures))
    });
    if !moving.is_ready() {
        return false;
    }
    let Some(moving) = software.moving.take() else {
        return false;
    };
    // The size comes with the next frame.
    let new_surface = primary.create_surface(window.clone(), 0, 0);
    let (new_renderer, pictures) = moving.finish();
    *surface = Surface::Primary(new_surface, Some(in_use.clone()));
    *renderer = Renderer::Primary(new_renderer);
    held.extend(pictures);
    #[cfg(feature = "geometry")]
    graphics::geometry::forget_all();
    true
}

impl<A, B> graphics::Compositor for Compositor<A, B>
where
    A: graphics::Compositor + Send + 'static,
    A::Renderer: image::Renderer<Handle = image::Handle>,
    B: graphics::Compositor,
{
    type Renderer = Renderer<A::Renderer, B::Renderer>;
    type Surface = Surface<A::Surface, B::Surface>;

    async fn with_backend(
        settings: graphics::Settings,
        display: impl compositor::Display + Clone,
        compatible_window: impl compositor::Window + Clone,
        shell: Shell,
        backend: Option<&str>,
    ) -> Result<Self, graphics::Error> {
        use std::env;

        let backends = backend
            .map(str::to_owned)
            .or_else(|| env::var("ICED_BACKEND").ok());

        let mut candidates: Vec<_> = backends
            .map(|backends| {
                backends
                    .split(',')
                    .filter(|candidate| !candidate.is_empty())
                    .map(str::to_owned)
                    .map(Some)
                    .collect()
            })
            .unwrap_or_default();

        if candidates.is_empty() {
            // Apochromatic: nobody asked for a renderer, so do not wait for the GPU.
            if let Some(compositor) = Self::paired(
                settings,
                display.clone(),
                compatible_window.clone(),
                shell.clone(),
            )
            .await
            {
                return Ok(compositor);
            }
            candidates.push(None);
        }

        let mut errors = vec![];

        for backend in candidates.iter().map(Option::as_deref) {
            match A::with_backend(
                settings,
                display.clone(),
                compatible_window.clone(),
                shell.clone(),
                backend,
            )
            .await
            {
                Ok(compositor) => return Ok(Self::Primary(compositor)),
                Err(error) => {
                    errors.push(error);
                }
            }

            match B::with_backend(
                settings,
                display.clone(),
                compatible_window.clone(),
                shell.clone(),
                backend,
            )
            .await
            {
                Ok(compositor) => return Ok(Self::Secondary(compositor)),
                Err(error) => {
                    errors.push(error);
                }
            }
        }

        Err(graphics::Error::List(errors))
    }

    fn create_renderer(&self) -> Self::Renderer {
        match self {
            Self::Primary(compositor) => {
                Renderer::Primary(compositor.create_renderer())
            }
            Self::Secondary(compositor) => Renderer::Secondary(Software::new(
                compositor.create_renderer(),
                false,
            )),
            // Also when the GPU is ready: what the window will draw is not
            // known until it starts painting.
            Self::Paired(compositor, pair) => Renderer::Secondary(
                Software::new(
                    compositor.create_renderer(),
                    !matches!(pair.gpu, Gpu::Failed),
                ),
            ),
        }
    }

    fn create_surface<W: compositor::Window + Clone>(
        &mut self,
        window: W,
        width: u32,
        height: u32,
    ) -> Self::Surface {
        match self {
            Self::Primary(compositor) => Surface::Primary(
                compositor.create_surface(window, width, height),
                None,
            ),
            Self::Secondary(compositor) | Self::Paired(compositor, ..) => {
                Surface::Secondary(
                    compositor.create_surface(window.clone(), width, height),
                    Arc::new(window),
                )
            }
        }
    }

    fn configure_surface(
        &mut self,
        surface: &mut Self::Surface,
        width: u32,
        height: u32,
    ) {
        match (self, surface) {
            (
                Self::Primary(compositor)
                | Self::Paired(_, Pair { gpu: Gpu::Ready(compositor), .. }),
                Surface::Primary(surface, _),
            ) => {
                compositor.configure_surface(surface, width, height);
            }
            (
                Self::Secondary(compositor) | Self::Paired(compositor, ..),
                Surface::Secondary(surface, _),
            ) => {
                compositor.configure_surface(surface, width, height);
            }
            _ => unreachable!(),
        }
    }

    fn load_font(&mut self, font: Cow<'static, [u8]>) {
        match self {
            Self::Primary(compositor)
            | Self::Paired(_, Pair { gpu: Gpu::Ready(compositor), .. }) => {
                compositor.load_font(font);
            }
            Self::Secondary(compositor) | Self::Paired(compositor, ..) => {
                compositor.load_font(font);
            }
        }
    }

    fn information(&self) -> compositor::Information {
        match self {
            Self::Primary(compositor)
            | Self::Paired(_, Pair { gpu: Gpu::Ready(compositor), .. }) => {
                compositor.information()
            }
            Self::Secondary(compositor) | Self::Paired(compositor, ..) => {
                compositor.information()
            }
        }
    }

    fn present(
        &mut self,
        renderer: &mut Self::Renderer,
        surface: &mut Self::Surface,
        viewport: &graphics::Viewport,
        background_color: Color,
        on_pre_present: impl FnOnce(),
    ) -> Result<(), compositor::SurfaceError> {
        if let Self::Paired(_, pair) = self {
            pair.held.retain(Held::is_wanted);
            let wants_primary = match renderer {
                Renderer::Primary(_) => true,
                Renderer::Secondary(software) => {
                    if matches!(pair.gpu, Gpu::Failed) {
                        software.pictures = None;
                        software.waiting = None;
                    } else if software.wants_primary
                        && software.waiting.is_none()
                        && software.demand.ready(Instant::now())
                    {
                        software.waiting = Some(pair.in_use.clone());
                    }
                    software.waiting.is_some()
                }
            };
            if wants_primary {
                if let Surface::Secondary(_, window) = &*surface {
                    pair.gpu.wake(&pair.start, window.clone());
                }
                let Pair {
                    gpu, held, in_use, ..
                } = pair;
                if let Some(primary) = gpu.look() {
                    // A surface that was lost is made anew before it is
                    // known which renderer draws on it.
                    if let (Renderer::Primary(_), Surface::Secondary(_, window)) =
                        (&*renderer, &*surface)
                    {
                        let made = primary.create_surface(window.clone(), 0, 0);
                        *surface = Surface::Primary(made, Some(in_use.clone()));
                        return Err(compositor::SurfaceError::Outdated);
                    }
                    if move_over(primary, renderer, surface, held, in_use) {
                        log::info!(target: "startup", "switched to hardware acceleration");
                        // Has the window drawn again, by its new renderer.
                        return Err(compositor::SurfaceError::Outdated);
                    }
                }
            } else if !pair.has_windows() && pair.held.is_empty() {
                // The one that wanted it may have closed meanwhile.
                let _ = pair.gpu.look();
                pair.gpu.sleep();
            }
        }
        match (self, renderer, surface) {
            (
                Self::Primary(compositor)
                | Self::Paired(_, Pair { gpu: Gpu::Ready(compositor), .. }),
                Renderer::Primary(renderer),
                Surface::Primary(surface, _),
            ) => compositor.present(
                renderer,
                surface,
                viewport,
                background_color,
                on_pre_present,
            ),
            (
                this,
                Renderer::Secondary(software),
                Surface::Secondary(surface, window),
            ) => {
                let (compositor, pair) = match this {
                    Self::Secondary(compositor) => (compositor, None),
                    Self::Paired(compositor, pair) => (compositor, Some(pair)),
                    Self::Primary(_) => unreachable!(),
                };
                let start = (software.wants_primary && software.pictures.is_some())
                    .then(Instant::now);
                let result = compositor.present(
                    software,
                    surface,
                    viewport,
                    background_color,
                    on_pre_present,
                );
                let now = Instant::now();
                if let Some(start) = start.filter(|_| result.is_ok()) {
                    // The next frame may be long in coming, so the driver
                    // starts here and not when that is drawn.
                    if software.demand.record(start, now)
                        && software.scrolls
                        && software.waiting.is_none()
                        && let Some(pair) = pair
                    {
                        software.waiting = Some(pair.in_use.clone());
                        pair.gpu.wake(&pair.start, window.clone());
                    }
                } else {
                    software.demand = Demand::default();
                }
                if result.is_ok()
                    && let Some(refresh) = software.refresh.of(window, now)
                {
                    let wait = software.pace.after(now, refresh);
                    if !wait.is_zero() {
                        std::thread::sleep(wait);
                    }
                }
                result
            }
            _ => unreachable!(),
        }
    }

    fn screenshot(
        &mut self,
        renderer: &mut Self::Renderer,
        viewport: &graphics::Viewport,
        background_color: Color,
    ) -> Vec<u8> {
        match (self, renderer) {
            (
                Self::Primary(compositor)
                | Self::Paired(_, Pair { gpu: Gpu::Ready(compositor), .. }),
                Renderer::Primary(renderer),
            ) => compositor.screenshot(renderer, viewport, background_color),
            (
                Self::Secondary(compositor) | Self::Paired(compositor, ..),
                Renderer::Secondary(renderer),
            ) => compositor.screenshot(renderer, viewport, background_color),
            _ => unreachable!(),
        }
    }
}

#[cfg(feature = "wgpu-bare")]
impl<A, B> iced_wgpu::primitive::Renderer for Renderer<A, B>
where
    A: iced_wgpu::primitive::Renderer,
    B: core::Renderer,
{
    fn draw_primitive(
        &mut self,
        bounds: Rectangle,
        primitive: impl iced_wgpu::Primitive,
    ) {
        match self {
            Self::Primary(renderer) => {
                renderer.draw_primitive(bounds, primitive);
            }
            Self::Secondary(_) => {
                log::warn!(
                    "Custom shader primitive is not supported with this renderer."
                );
            }
        }
    }
}

#[cfg(feature = "geometry")]
mod geometry {
    use super::Renderer;
    use crate::core::{Point, Radians, Rectangle, Size, Svg, Vector};
    use crate::graphics::cache::{self, Cached};
    use crate::graphics::geometry::{self, Fill, Image, Path, Stroke, Text};

    impl<A, B> geometry::Renderer for Renderer<A, B>
    where
        A: geometry::Renderer,
        B: geometry::Renderer,
    {
        type Geometry = Geometry<A::Geometry, B::Geometry>;
        type Frame = Frame<A::Frame, B::Frame>;

        fn new_frame(&self, bounds: Rectangle) -> Self::Frame {
            match self {
                Self::Primary(renderer) => {
                    Frame::Primary(renderer.new_frame(bounds))
                }
                Self::Secondary(renderer) => {
                    Frame::Secondary(renderer.new_frame(bounds))
                }
            }
        }

        fn draw_geometry(&mut self, geometry: Self::Geometry) {
            match (self, geometry) {
                (Self::Primary(renderer), Geometry::Primary(geometry)) => {
                    renderer.draw_geometry(geometry);
                }
                (Self::Secondary(renderer), Geometry::Secondary(geometry)) => {
                    renderer.draw_geometry(geometry);
                }
                _ => unreachable!(),
            }
        }
    }

    #[derive(Debug, Clone)]
    pub enum Geometry<A, B> {
        Primary(A),
        Secondary(B),
    }

    impl<A, B> Cached for Geometry<A, B>
    where
        A: Cached,
        B: Cached,
    {
        type Cache = Geometry<A::Cache, B::Cache>;

        fn load(cache: &Self::Cache) -> Self {
            match cache {
                Geometry::Primary(cache) => Self::Primary(A::load(cache)),
                Geometry::Secondary(cache) => Self::Secondary(B::load(cache)),
            }
        }

        fn cache(
            self,
            group: cache::Group,
            previous: Option<Self::Cache>,
        ) -> Self::Cache {
            match (self, previous) {
                (
                    Self::Primary(geometry),
                    Some(Geometry::Primary(previous)),
                ) => Geometry::Primary(geometry.cache(group, Some(previous))),
                (Self::Primary(geometry), None) => {
                    Geometry::Primary(geometry.cache(group, None))
                }
                (
                    Self::Secondary(geometry),
                    Some(Geometry::Secondary(previous)),
                ) => Geometry::Secondary(geometry.cache(group, Some(previous))),
                (Self::Secondary(geometry), None) => {
                    Geometry::Secondary(geometry.cache(group, None))
                }
                _ => unreachable!(),
            }
        }
    }

    #[derive(Debug)]
    pub enum Frame<A, B> {
        Primary(A),
        Secondary(B),
    }

    impl<A, B> geometry::frame::Backend for Frame<A, B>
    where
        A: geometry::frame::Backend,
        B: geometry::frame::Backend,
    {
        type Geometry = Geometry<A::Geometry, B::Geometry>;

        fn width(&self) -> f32 {
            delegate!(self, frame, frame.width())
        }

        fn height(&self) -> f32 {
            delegate!(self, frame, frame.height())
        }

        fn size(&self) -> Size {
            delegate!(self, frame, frame.size())
        }

        fn center(&self) -> Point {
            delegate!(self, frame, frame.center())
        }

        fn fill(&mut self, path: &Path, fill: impl Into<Fill>) {
            delegate!(self, frame, frame.fill(path, fill));
        }

        fn fill_rectangle(
            &mut self,
            top_left: Point,
            size: Size,
            fill: impl Into<Fill>,
        ) {
            delegate!(self, frame, frame.fill_rectangle(top_left, size, fill));
        }

        fn stroke<'a>(&mut self, path: &Path, stroke: impl Into<Stroke<'a>>) {
            delegate!(self, frame, frame.stroke(path, stroke));
        }

        fn stroke_rectangle<'a>(
            &mut self,
            top_left: Point,
            size: Size,
            stroke: impl Into<Stroke<'a>>,
        ) {
            delegate!(
                self,
                frame,
                frame.stroke_rectangle(top_left, size, stroke)
            );
        }

        fn stroke_text<'a>(
            &mut self,
            text: impl Into<Text>,
            stroke: impl Into<Stroke<'a>>,
        ) {
            delegate!(self, frame, frame.stroke_text(text, stroke));
        }

        fn fill_text(&mut self, text: impl Into<Text>) {
            delegate!(self, frame, frame.fill_text(text));
        }

        fn draw_image(&mut self, bounds: Rectangle, image: impl Into<Image>) {
            delegate!(self, frame, frame.draw_image(bounds, image));
        }

        fn draw_svg(&mut self, bounds: Rectangle, svg: impl Into<Svg>) {
            delegate!(self, frame, frame.draw_svg(bounds, svg));
        }

        fn push_transform(&mut self) {
            delegate!(self, frame, frame.push_transform());
        }

        fn pop_transform(&mut self) {
            delegate!(self, frame, frame.pop_transform());
        }

        fn draft(&mut self, bounds: Rectangle) -> Self {
            match self {
                Self::Primary(frame) => Self::Primary(frame.draft(bounds)),
                Self::Secondary(frame) => Self::Secondary(frame.draft(bounds)),
            }
        }

        fn paste(&mut self, frame: Self) {
            match (self, frame) {
                (Self::Primary(target), Self::Primary(source)) => {
                    target.paste(source);
                }
                (Self::Secondary(target), Self::Secondary(source)) => {
                    target.paste(source);
                }
                _ => unreachable!(),
            }
        }

        fn translate(&mut self, translation: Vector) {
            delegate!(self, frame, frame.translate(translation));
        }

        fn rotate(&mut self, angle: impl Into<Radians>) {
            delegate!(self, frame, frame.rotate(angle));
        }

        fn scale(&mut self, scale: impl Into<f32>) {
            delegate!(self, frame, frame.scale(scale));
        }

        fn scale_nonuniform(&mut self, scale: impl Into<Vector>) {
            delegate!(self, frame, frame.scale_nonuniform(scale));
        }

        fn into_geometry(self) -> Self::Geometry {
            match self {
                Frame::Primary(frame) => {
                    Geometry::Primary(frame.into_geometry())
                }
                Frame::Secondary(frame) => {
                    Geometry::Secondary(frame.into_geometry())
                }
            }
        }
    }
}

impl<A, B> renderer::Headless for Renderer<A, B>
where
    A: renderer::Headless,
    B: renderer::Headless,
{
    async fn new(
        default_font: Font,
        default_text_size: Pixels,
        backend: Option<&str>,
    ) -> Option<Self> {
        if let Some(renderer) =
            A::new(default_font, default_text_size, backend).await
        {
            return Some(Self::Primary(renderer));
        }

        B::new(default_font, default_text_size, backend)
            .await
            .map(|renderer| Self::Secondary(Software::new(renderer, false)))
    }

    fn name(&self) -> String {
        delegate!(self, renderer, renderer.name())
    }

    fn screenshot(
        &mut self,
        size: Size<u32>,
        scale_factor: f32,
        background_color: Color,
    ) -> Vec<u8> {
        match self {
            crate::fallback::Renderer::Primary(renderer) => {
                renderer.screenshot(size, scale_factor, background_color)
            }
            crate::fallback::Renderer::Secondary(renderer) => {
                renderer.screenshot(size, scale_factor, background_color)
            }
        }
    }
}

impl<A, B> compositor::Default for Renderer<A, B>
where
    A: compositor::Default + image::Renderer<Handle = image::Handle>,
    A::Compositor: Send + 'static,
    B: compositor::Default,
{
    type Compositor = Compositor<A::Compositor, B::Compositor>;
}
