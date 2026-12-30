//! State of one PDF window: layout, caches, selection and search, and the
//! scheduling that keeps visible tiles rendered.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use apochromatic_pdf::engine::{Bitmap, Link, LinkTarget, PageDisplay, SearchHit};
use apochromatic_pdf::geometry::{PixelRect, Point, Rect, Size};
use apochromatic_pdf::reading::PageText;
use apochromatic_pdf::worker::{
    DocumentHandle, DocumentInfo, FindEvent, Grown, RenderPool, Ticket,
};
use iced::Task;
use iced::widget::image::Handle;

use super::layout::{self, Area, Fit, Layout, ViewMode};
use apochromatic_pdf::worker::{Edited, PageMarkup, Restructured};
use packed::Tile;
pub use pages::Pick;

pub mod editing;
mod packed;
pub mod pages;
pub mod selection;
pub use editing::{Editing, FieldEdit, TextEdit};
pub use selection::{Extend, Granularity, TextSelection};

/// Device pixels across a page preview, used until sharp tiles arrive and
/// for sidebar thumbnails.
const PREVIEW_WIDTH: f32 = 320.0;
const TILE_BUDGET_BYTES: usize = 128 * 1024 * 1024;
/// How long the view must be left alone before tiles out of it are let go.
const TILES_REST: Duration = Duration::from_secs(5);
/// Pages on either side of those shown that stay read, with their preview.
const PAGES_AROUND: usize = 8;
const ZOOM_STEP: f32 = 1.25;
/// Logical pixels inside the view's edge where a drag starts scrolling.
const EDGE_ZONE: f32 = 6.0;
/// Pixels scrolled per step for each pixel the pointer is into that zone
/// or past the edge, up to `EDGE_STEP_MAX`.
const EDGE_SPEED: f32 = 0.35;
const EDGE_STEP_MAX: f32 = 24.0;
/// Time between steps of scrolling at the edge: about one frame.
const EDGE_TICK: Duration = Duration::from_millis(16);
const LATENCY_SAMPLES: usize = 4096;
/// How long the view's size must hold before tiles render at its new zoom.
const RESIZE_SETTLE: Duration = Duration::from_millis(120);
/// How many of the nearest other zooms can stand in for missing tiles.
const STAND_IN_ZOOMS: usize = 2;

#[derive(Clone)]
pub struct SharedDisplay(pub Arc<dyn PageDisplay>);

impl std::fmt::Debug for SharedDisplay {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PageDisplay")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub page: usize,
    /// Bumped each time the page changes, so older tiles can stand in
    /// until the new ones arrive.
    pub generation: u32,
    /// Device pixels per point, times 1000.
    pub scale: u32,
    pub x: i32,
    pub y: i32,
}

fn scale_key(scale: f32) -> u32 {
    (scale * 1000.0).round() as u32
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    In,
    Out,
    ActualSize,
    FitWidth,
    FitPage,
    /// Multiply by a factor around a point in the view (logical pixels).
    By {
        factor: f32,
        anchor: (f32, f32),
    },
}

#[derive(Debug, Clone)]
pub enum PdfMessage {
    /// Unobscured document area and the heights of the bars floating over its top and bottom.
    ViewChanged(Area, (f32, f32)),
    DeviceScale(f32),
    DisplayReady(usize, Option<SharedDisplay>),
    PreviewReady(usize, Option<Handle>),
    TileReady(TileKey, Option<(Handle, usize)>),
    TextReady(usize, Option<Arc<PageText>>),
    /// The document is ready for edits, or why it takes none.
    Secured(Result<(), String>),
    LinksReady(usize, Vec<Link>),
    Zoom(Zoom),
    /// Scroll the view by this much, for a drag that pans.
    Pan {
        dx: f32,
        dy: f32,
    },
    SetMode(ViewMode),
    GoTo {
        page: usize,
        point: Option<Point>,
    },
    NextPage,
    PreviousPage,
    /// Scroll by logical pixels.
    ScrollBy {
        dx: f32,
        dy: f32,
    },
    /// Mouse press in document space, with the click count (1 to 4).
    Press {
        x: f32,
        y: f32,
        clicks: u8,
    },
    Drag {
        x: f32,
        y: f32,
    },
    Release {
        x: f32,
        y: f32,
    },
    /// Moves the end of the text selection from the keyboard.
    Extend(Extend),
    /// Shift held during a press or drag.
    Shift(bool),
    /// The command key (Ctrl, ⌘ on macOS) is held, so a drag pans.
    Command(bool),
    /// A pan by dragging started or ended.
    Panning(bool),
    MarkupReady(usize, u32, Option<PageMarkup>),
    Commented(Result<(), String>),
    Edited(editing::Sent, Result<Edited, String>),
    Editing(editing::EditMessage),
    SearchChanged(String),
    SearchEvents(u64, Vec<FindEvent>),
    /// More of the document has been laid out.
    Grown(Grown),
    LastPage,
    NextMatch,
    PreviousMatch,
    /// A result about pages, from before or after the page numbers last
    /// changed; stale ones are dropped.
    Fresh(u64, Box<PdfMessage>),
    /// A step of scrolling while an annotation is dragged at the view's edge.
    EdgeScroll,
    /// Time to see whether the view's size has come to rest.
    SizeSettled,
    /// Time to see whether the view was left alone.
    Rested,
    Restructured(pages::PagesSent, Result<Restructured, String>),
}

/// Something the app must do on the viewer's behalf.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    ScrollTo {
        x: f32,
        y: f32,
    },
    OpenUri(String),
    /// The document changed; autosave it.
    Changed,
    /// Pages were added, removed, moved or changed: thumbnails, outline
    /// and notes need loading again.
    PagesChanged,
    /// Pages joined at the end; `finished` when there are no more to come.
    PagesAdded {
        finished: bool,
    },
    Notice(String),
    /// Selected text or an area is being dragged out of the document.
    DragOut(editing::Outgoing),
}

/// A page to show once it is laid out, unless the reader moves on first.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Awaited {
    /// The last page of all when `None`.
    page: Option<usize>,
    point: Option<Point>,
    /// Where the view was when it was asked for.
    from: (f32, f32),
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub query: String,
    generation: u64,
    ticket: Option<Ticket>,
    /// Matches in document order.
    pub matches: Vec<(usize, SearchHit)>,
    pub current: Option<usize>,
    pub finished: bool,
}

pub struct PdfViewer {
    pub handle: DocumentHandle,
    pub info: DocumentInfo,
    pool: Arc<RenderPool>,
    pub mode: ViewMode,
    pub fit: Fit,
    pub layout: Layout,
    pub view: Area,
    pub(super) bar_insets: (f32, f32),
    pub device_scale: f32,
    /// Whether the window has said its scale and the view its size. Tiles
    /// made before would be of the wrong size, and drawn twice.
    scale_known: bool,
    view_known: bool,
    /// The page the view is anchored to, for single page modes and fits.
    pub current: usize,
    displays: HashMap<usize, Arc<dyn PageDisplay>>,
    displays_requested: HashSet<usize>,
    /// Pages asked for before they changed, whose answer may be the old one.
    displays_late: HashSet<usize>,
    /// Pages whose thumbnail shows them as they were.
    previews_outdated: HashSet<usize>,
    pub previews: HashMap<usize, Handle>,
    previews_requested: HashSet<usize>,
    /// Sidebar thumbnails waiting for their page to load.
    thumbnails_waiting: HashSet<usize>,
    /// The first and last page the sidebar last showed.
    thumbnails_shown: Option<(usize, usize)>,
    tiles: HashMap<TileKey, (Tile, usize, u64)>,
    /// Count unpacked pixels so turning back reaches as far as before.
    tile_bytes: usize,
    /// When the view last needed something.
    active_at: Instant,
    /// Whether a `Rested` check is already on its way.
    rest_pending: bool,
    tiles_in_flight: HashMap<TileKey, (Ticket, Instant)>,
    /// Request to arrival time of recent tiles, for benchmarks.
    pub tile_latencies: VecDeque<Duration>,
    use_clock: u64,
    pub texts: HashMap<usize, Arc<PageText>>,
    texts_requested: HashSet<usize>,
    pub links: HashMap<usize, Vec<Link>>,
    links_requested: HashSet<usize>,
    pub selection: Option<TextSelection>,
    selecting: selection::Selecting,
    press: Option<(f32, f32)>,
    dragged: bool,
    copying: Option<selection::Copying>,
    /// A zoom and a point of the first page, as fractions of its size, to
    /// centre once the view's real size is known.
    pub pending_view: Option<(f32, (f32, f32))>,
    /// Where an annotation drag last had the pointer, in document space,
    /// for scrolling while it is at the view's edge.
    edge: Option<(f32, f32)>,
    /// A step of that scrolling is on its way.
    edge_ticking: bool,
    /// When the view last changed size, until it has rested.
    resized_at: Option<Instant>,
    /// Whether a `SizeSettled` check is already on its way.
    settle_pending: bool,
    /// More pages may still join at the end.
    pub growing: bool,
    awaited: Option<Awaited>,
    pub search: SearchState,
    requests: Vec<Request>,
    pub markup: HashMap<usize, PageMarkup>,
    markup_requested: HashSet<usize>,
    generations: HashMap<usize, u32>,
    pub edit: Editing,
    shift: bool,
    /// Kept here rather than in the canvas, whose state is made anew when
    /// the layout around it changes, as a redraw can.
    command: bool,
    panning: bool,
    /// Bumped whenever page numbers change.
    epoch: u64,
    /// Pages chosen in the sidebar, for page edits.
    pub selected_pages: std::collections::BTreeSet<usize>,
}

impl PdfViewer {
    pub fn new(handle: DocumentHandle, info: DocumentInfo, pool: Arc<RenderPool>) -> Self {
        let view = Area {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 700.0,
        };
        let fit = Fit::Width;
        let zoom = layout::resolve_zoom(
            fit,
            ViewMode::Continuous,
            &info.page_sizes,
            0,
            size_of(&view),
        );
        let layout = layout::layout(
            ViewMode::Continuous,
            &info.page_sizes,
            0,
            zoom,
            size_of(&view),
        );
        Self {
            handle,
            info,
            pool,
            mode: ViewMode::Continuous,
            fit,
            layout,
            view,
            bar_insets: (0.0, 0.0),
            device_scale: 1.0,
            scale_known: false,
            view_known: false,
            current: 0,
            displays: HashMap::new(),
            displays_requested: HashSet::new(),
            displays_late: HashSet::new(),
            previews_outdated: HashSet::new(),
            previews: HashMap::new(),
            previews_requested: HashSet::new(),
            thumbnails_waiting: HashSet::new(),
            thumbnails_shown: None,
            tiles: HashMap::new(),
            tile_bytes: 0,
            active_at: Instant::now(),
            rest_pending: false,
            tiles_in_flight: HashMap::new(),
            tile_latencies: VecDeque::new(),
            use_clock: 0,
            texts: HashMap::new(),
            texts_requested: HashSet::new(),
            links: HashMap::new(),
            links_requested: HashSet::new(),
            selection: None,
            selecting: selection::Selecting::default(),
            press: None,
            dragged: false,
            copying: None,
            pending_view: None,
            edge: None,
            edge_ticking: false,
            resized_at: None,
            settle_pending: false,
            growing: false,
            awaited: None,
            search: SearchState::default(),
            requests: Vec::new(),
            markup: HashMap::new(),
            markup_requested: HashSet::new(),
            generations: HashMap::new(),
            edit: Editing::default(),
            shift: false,
            command: false,
            panning: false,
            epoch: 0,
            selected_pages: std::collections::BTreeSet::new(),
        }
    }

    /// Runs `future` and makes its result a message, dropped if the page
    /// numbers change before it arrives.
    fn current<T: Send + 'static>(
        &self,
        future: impl std::future::Future<Output = T> + Send + 'static,
        message: impl FnOnce(T) -> PdfMessage + Send + 'static,
    ) -> Task<PdfMessage> {
        let epoch = self.epoch;
        Task::perform(future, move |result| {
            PdfMessage::Fresh(epoch, Box::new(message(result)))
        })
    }

    pub fn shift(&self) -> bool {
        self.shift
    }

    pub fn command(&self) -> bool {
        self.command
    }

    pub fn panning(&self) -> bool {
        self.panning
    }

    pub fn page_count(&self) -> usize {
        self.info.page_sizes.len()
    }

    /// Requests collected since the last call.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Device pixels per point for the current zoom.
    pub fn render_scale(&self) -> f32 {
        layout::points_to_pixels(self.layout.zoom) * self.device_scale
    }

    /// The tile, or the one from before the page last changed while the
    /// new one renders.
    pub fn tile(&self, key: &TileKey) -> Option<&Handle> {
        self.tiles
            .get(key)
            .or_else(|| {
                let previous = TileKey {
                    generation: key.generation.checked_sub(1)?,
                    ..*key
                };
                self.tiles.get(&previous)
            })
            .map(|(tile, _, _)| tile.image())
    }

    /// Tiles of `page` at the nearest other zooms with their device pixels per point, nearest last.
    pub fn stand_in_tiles(&self, page: usize) -> Vec<(PixelRect, f32, &Handle)> {
        let generation = self.generation(page);
        let scale = scale_key(self.render_scale());
        let distance = |key: &TileKey| (key.scale as f32 / scale as f32).ln().abs();
        let mut tiles: Vec<_> = self
            .tiles
            .iter()
            .filter(|(key, _)| {
                key.page == page && key.generation == generation && key.scale != scale
            })
            .filter_map(|(key, (tile, _, _))| {
                let handle = tile.image();
                let Handle::Rgba { width, height, .. } = handle else {
                    return None;
                };
                let pixels = PixelRect {
                    x: key.x,
                    y: key.y,
                    width: *width,
                    height: *height,
                };
                Some((distance(key), pixels, key.scale as f32 / 1000.0, handle))
            })
            .collect();
        let mut zooms: Vec<f32> = Vec::new();
        for (distance, ..) in &tiles {
            if !zooms.contains(distance) {
                zooms.push(*distance);
            }
        }
        zooms.sort_by(f32::total_cmp);
        if let Some(&farthest) = zooms.get(STAND_IN_ZOOMS - 1) {
            tiles.retain(|(distance, ..)| *distance <= farthest);
        }
        tiles.sort_by(|a, b| b.0.total_cmp(&a.0));
        tiles
            .into_iter()
            .map(|(_, pixels, scale, handle)| (pixels, scale, handle))
            .collect()
    }

    pub fn tile_key(&self, page: usize, tile: &PixelRect) -> TileKey {
        TileKey {
            page,
            generation: self.generation(page),
            scale: scale_key(self.render_scale()),
            x: tile.x,
            y: tile.y,
        }
    }

    fn painted_area(&self) -> Area {
        let (top, bottom) = self.bar_insets;
        self.view.inset_vertical(-top, -bottom)
    }

    /// Whether every tile the view needs of `page` is drawn at its current
    /// generation.
    pub fn page_tiles_ready(&self, page: usize) -> bool {
        let Some(area) = self.layout.page_area(page) else {
            return true;
        };
        layout::visible_tiles(&area, &self.painted_area(), self.device_scale)
            .iter()
            .all(|tile| self.tiles.contains_key(&self.tile_key(page, tile)))
    }

    /// Whether the page in view is there, sharp.
    pub fn is_shown(&self) -> bool {
        self.scale_known && self.view_known && self.page_tiles_ready(self.current)
    }

    pub fn generation(&self, page: usize) -> u32 {
        self.generations.get(&page).copied().unwrap_or(0)
    }

    pub fn page_label(&self, page: usize) -> String {
        self.info
            .page_labels
            .get(page)
            .cloned()
            .flatten()
            .unwrap_or_else(|| (page + 1).to_string())
    }

    /// How many characters the longest page number or label has.
    pub fn longest_label(&self) -> usize {
        let labels = self.info.page_labels.iter().flatten();
        let last = self.page_count().max(1).to_string().len();
        labels
            .map(|label| label.chars().count())
            .fold(last, usize::max)
    }

    fn relayout(&mut self) {
        let viewport = size_of(&self.view);
        let zoom = layout::resolve_zoom(
            self.fit,
            self.mode,
            &self.info.page_sizes,
            self.current,
            viewport,
        );
        self.layout = layout::layout(
            self.mode,
            &self.info.page_sizes,
            self.current,
            zoom,
            viewport,
        );
    }

    pub fn update(&mut self, message: PdfMessage) -> Task<PdfMessage> {
        let task = self.respond(message);
        match self.secure_edits() {
            Some(secured) => Task::batch([task, secured]),
            None => task,
        }
    }

    fn respond(&mut self, message: PdfMessage) -> Task<PdfMessage> {
        if (self.edit.pages_pending || self.edit.comments.busy())
            && matches!(message, PdfMessage::Press { .. } | PdfMessage::Editing(_))
        {
            return Task::none();
        }
        match message {
            PdfMessage::ViewChanged(view, insets) => {
                let resized = (view.width, view.height) != (self.view.width, self.view.height);
                self.view = view;
                self.view_known = true;
                self.bar_insets = insets;
                if let Some((zoom, fraction)) = self.pending_view.take() {
                    self.center_on(zoom, fraction);
                    return self.schedule();
                }
                self.follow_view();
                // A fit takes the new size; a zoom stays as it is, but the
                // pages are laid out again in the new width, or a window
                // leaving fullscreen keeps the fullscreen's wide margins.
                if resized {
                    self.relayout_in_place();
                    self.resized_at = Some(Instant::now());
                    return Task::batch([self.schedule(), self.settle_later()]);
                }
                self.schedule()
            }
            PdfMessage::SizeSettled => {
                self.settle_pending = false;
                if self
                    .resized_at
                    .is_some_and(|resized| resized.elapsed() < RESIZE_SETTLE)
                {
                    return self.settle_later();
                }
                self.resized_at = None;
                self.schedule()
            }
            PdfMessage::Rested => {
                self.rest_pending = false;
                if self.rests_in().is_zero() {
                    // The next thing the view needs starts the clock again.
                    self.let_go_of_tiles();
                    self.let_go_of_pages();
                    #[cfg(all(target_os = "linux", target_env = "gnu"))]
                    crate::rest::heap::trim_later();
                    return Task::none();
                }
                self.rest_later()
            }
            PdfMessage::DeviceScale(scale) => {
                self.device_scale = scale;
                self.scale_known = true;
                self.schedule()
            }
            PdfMessage::DisplayReady(page, display) => {
                let Some(SharedDisplay(display)) = display else {
                    self.displays_requested.remove(&page);
                    // Without the page its text will not come either.
                    return self.text_settled(page);
                };
                if self.displays_late.remove(&page) {
                    self.displays_requested.remove(&page);
                    return self.ensure_display(page);
                }
                self.displays.insert(page, Arc::clone(&display));
                let text = if self.text_is_wanted(page) {
                    self.request_text(page, &display)
                } else {
                    Task::none()
                };
                let waiting = self.thumbnails_waiting.remove(&page);
                let thumbnail = if self.previews_outdated.remove(&page) {
                    self.refresh_preview(page, &display)
                } else if waiting {
                    self.request_preview(page, &display, 12)
                } else {
                    Task::none()
                };
                Task::batch([text, thumbnail, self.schedule()])
            }
            PdfMessage::PreviewReady(page, handle) => {
                if let Some(handle) = handle {
                    self.previews.insert(page, handle);
                    self.let_go_of_pages();
                } else {
                    self.previews_requested.remove(&page);
                }
                Task::none()
            }
            PdfMessage::TileReady(key, result) => {
                if let Some((_, requested)) = self.tiles_in_flight.remove(&key) {
                    if self.tile_latencies.len() == LATENCY_SAMPLES {
                        self.tile_latencies.pop_front();
                    }
                    self.tile_latencies.push_back(requested.elapsed());
                }
                if let Some((handle, bytes)) = result {
                    // The page's previous look is no longer needed here.
                    if let Some(previous) = key.generation.checked_sub(1)
                        && let Some((_, old_bytes, _)) = self.tiles.remove(&TileKey {
                            generation: previous,
                            ..key
                        })
                    {
                        self.tile_bytes -= old_bytes;
                    }
                    self.use_clock += 1;
                    self.tile_bytes += bytes;
                    // A cancelled render can finish after its replacement.
                    if let Some((_, old_bytes, _)) = self
                        .tiles
                        .insert(key, (Tile::New(handle), bytes, self.use_clock))
                    {
                        self.tile_bytes -= old_bytes;
                    }
                    self.evict_tiles();
                }
                self.settle_lift();
                Task::none()
            }
            PdfMessage::TextReady(page, text) => {
                match text {
                    Some(text) => {
                        self.texts.insert(page, text);
                    }
                    None => {
                        self.texts_requested.remove(&page);
                    }
                }
                self.text_settled(page)
            }
            PdfMessage::LinksReady(page, links) => {
                self.links.insert(page, links);
                Task::none()
            }
            PdfMessage::Zoom(zoom) => self.zoom(zoom),
            // The window scrolls the view for it.
            PdfMessage::Pan { .. } => Task::none(),
            PdfMessage::SetMode(mode) => {
                self.mode = mode;
                if mode == ViewMode::SinglePage {
                    self.relayout();
                    self.scroll_to(0.0, 0.0);
                } else {
                    self.relayout_in_place();
                }
                self.schedule()
            }
            PdfMessage::GoTo { page, point } => self.go_to(page, point),
            PdfMessage::NextPage => self.step_page(1),
            PdfMessage::PreviousPage => self.step_page(-1),
            PdfMessage::ScrollBy { dx, dy } => {
                self.scroll_by(dx, dy);
                self.schedule()
            }
            PdfMessage::Press { x, y, clicks } => self.press(x, y, clicks),
            PdfMessage::Drag { x, y } => {
                self.drag(x, y);
                self.edge = self.edge_scrolls().then_some((x, y));
                Task::batch([
                    self.request_draft(),
                    self.start_edge_scroll(),
                    self.drag_out_when_read(),
                ])
            }
            PdfMessage::EdgeScroll => {
                self.edge_ticking = false;
                self.edge_scroll()
            }
            PdfMessage::Release { x, y } => {
                self.edge = None;
                self.release(x, y)
            }
            PdfMessage::Extend(how) => self.extend(how),
            PdfMessage::Shift(shift) => {
                self.shift = shift;
                self.request_draft()
            }
            PdfMessage::Command(command) => {
                self.command = command;
                Task::none()
            }
            PdfMessage::Panning(panning) => {
                self.panning = panning;
                Task::none()
            }
            PdfMessage::MarkupReady(page, generation, markup) => {
                if generation != self.generations.get(&page).copied().unwrap_or(0) {
                    return Task::none();
                }
                match markup {
                    Some(markup) => {
                        self.markup.insert(page, markup);
                    }
                    None => {
                        self.markup_requested.remove(&page);
                    }
                }
                Task::none()
            }
            PdfMessage::Edited(sent, result) => self.edited(sent, result),
            PdfMessage::Commented(result) => self.commented(result),
            PdfMessage::Secured(result) => self.secured(result),
            PdfMessage::Editing(message) => self.editing(message),
            PdfMessage::SearchChanged(query) => self.start_search(query),
            PdfMessage::SearchEvents(generation, events) => Task::batch(
                events
                    .into_iter()
                    .map(|event| self.search_event(generation, event)),
            ),
            PdfMessage::Grown(grown) => self.grown(grown),
            PdfMessage::LastPage => {
                let task = self.go_to(self.page_count().saturating_sub(1), None);
                if self.growing {
                    self.wait_for(None, None);
                }
                task
            }
            PdfMessage::NextMatch => self.step_match(1),
            PdfMessage::PreviousMatch => self.step_match(-1),
            PdfMessage::Fresh(epoch, message) if epoch == self.epoch => self.update(*message),
            PdfMessage::Fresh(_, stale) => {
                // A page change made this reply too old to display, but
                // its edit has finished and is included in the page save.
                if matches!(*stale, PdfMessage::Edited(..)) {
                    self.edit.pending = self.edit.pending.saturating_sub(1);
                }
                Task::none()
            }
            PdfMessage::Restructured(sent, result) => self.restructured(sent, result),
        }
    }

    fn wait_for(&mut self, page: Option<usize>, point: Option<Point>) {
        self.awaited = Some(Awaited {
            page,
            point,
            from: (self.view.x, self.view.y),
        });
    }

    /// Adds pages laid out since the document opened. What is on screen
    /// stays where it is, at the zoom it has.
    fn grown(&mut self, grown: Grown) -> Task<PdfMessage> {
        let before = self.page_count();
        self.growing = !grown.finished;
        for page in grown.changed {
            self.outdate(page);
        }
        if grown.first != before {
            return Task::none();
        }
        if !grown.page_sizes.is_empty() {
            let everything = self.everything();
            let all_text = self
                .selection
                .is_some_and(|selection| Some(selection) == everything);
            let all_copied = (self.copying.as_ref())
                .is_some_and(|copying| Some(copying.selection) == everything);
            let all_pages = before > 1 && self.selected_pages.len() == before;
            self.info.page_sizes.extend(grown.page_sizes);
            self.info.page_labels.extend(grown.page_labels);
            let everything = self.everything();
            if all_text {
                self.selection = everything;
            }
            if all_copied && let (Some(copying), Some(all)) = (&mut self.copying, everything) {
                copying.selection = all;
            }
            if all_pages {
                self.select_all_pages();
            }
            // A wider page further on must not change the zoom of the one
            // being read. Two pages are fitted as a pair, which the first
            // page alone was not.
            let zoom = (self.mode != ViewMode::TwoPages).then_some(self.layout.zoom);
            self.relayout_in_place_at(zoom);
        }
        if grown.finished {
            // Links to pages that were not known yet lead somewhere now.
            self.links.clear();
            self.links_requested.clear();
        }
        self.requests.push(Request::PagesAdded {
            finished: grown.finished,
        });
        let arrived = self.awaited.and_then(|awaited| {
            let (x, y) = awaited.from;
            if (self.view.x - x).abs() > 1.0 || (self.view.y - y).abs() > 1.0 {
                self.awaited = None;
                return None;
            }
            let page = match awaited.page {
                Some(page) => (page < self.page_count()).then_some(page),
                None => grown.finished.then(|| self.page_count() - 1),
            };
            if page.is_some() || grown.finished {
                self.awaited = None;
            }
            Some((page?, awaited.point))
        });
        match arrived {
            Some((page, point)) => self.go_to(page, point),
            None => self.schedule(),
        }
    }

    /// Asks for `page` again: it looks different now. What is on screen stays
    /// until the new look is there.
    fn outdate(&mut self, page: usize) {
        if self.displays.remove(&page).is_none() && self.displays_requested.contains(&page) {
            // The answer on its way may show the page as it was.
            self.displays_late.insert(page);
        } else {
            self.displays_requested.remove(&page);
        }
        *self.generations.entry(page).or_insert(0) += 1;
        self.texts.remove(&page);
        self.texts_requested.remove(&page);
        self.outdate_selection(page);
        if self.previews_requested.remove(&page) {
            self.previews_outdated.insert(page);
        }
    }

    /// Keep the top-left point and its distance from the page edge. A
    /// toolbar change must preserve both the first margin and a zoomed
    /// single page's pan position.
    fn relayout_in_place(&mut self) {
        self.relayout_in_place_at(None);
    }

    /// The same at `zoom`, or at the one the view is fitted to.
    fn relayout_in_place_at(&mut self, zoom: Option<f32>) {
        let anchor = self
            .layout
            .hit_nearest(self.view.x, self.view.y)
            .and_then(|(page, point)| {
                let (x, y) = self.layout.to_document(page, point)?;
                Some((page, point, x - self.view.x, y - self.view.y))
            });
        match zoom {
            Some(zoom) => {
                self.layout = layout::layout(
                    self.mode,
                    &self.info.page_sizes,
                    self.current,
                    zoom,
                    size_of(&self.view),
                );
            }
            None => self.relayout(),
        }
        if let Some((page, point, dx, dy)) = anchor
            && let Some((x, y)) = self.layout.to_document(page, point)
        {
            let (x, y) = (x - dx, y - dy);
            // Scrolling to where the view already is would stop a scroll
            // that is under way.
            if zoom.is_none() || (x - self.view.x).abs() > 0.5 || (y - self.view.y).abs() > 0.5 {
                self.scroll_to(x, y);
            }
        }
    }

    /// Zooms to `zoom` with the point of the first page at `fraction` of
    /// its size in the middle of the view.
    fn center_on(&mut self, zoom: f32, fraction: (f32, f32)) {
        let Some(size) = self.info.page_sizes.first().copied() else {
            return;
        };
        self.fit = Fit::Zoom(zoom);
        self.relayout();
        let point = Point::new(fraction.0 * size.width, fraction.1 * size.height);
        if let Some((x, y)) = self.layout.to_document(0, point) {
            self.scroll_to(x - self.view.width / 2.0, y - self.view.height / 2.0);
        }
    }

    /// The zoom, and the point of the first page in the middle of the view
    /// as fractions of its size, when the zoom is not a fit.
    pub fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        if !matches!(self.fit, Fit::Zoom(_)) {
            return None;
        }
        let size = self.info.page_sizes.first()?;
        let (page, point) = self.layout.hit_nearest(
            self.view.x + self.view.width / 2.0,
            self.view.y + self.view.height / 2.0,
        )?;
        (page == 0).then(|| {
            (
                self.layout.zoom,
                (
                    point.x / size.width.max(1.0),
                    point.y / size.height.max(1.0),
                ),
            )
        })
    }

    /// How far to scroll for one step while a drag has the pointer at `x`,
    /// `y`: nothing inside the view, more the farther past its edge.
    fn edge_velocity(&self, x: f32, y: f32) -> (f32, f32) {
        let axis = |position: f32, start: f32, length: f32| {
            let (low, high) = (start + EDGE_ZONE, start + length - EDGE_ZONE);
            if position < low {
                -((low - position) * EDGE_SPEED).min(EDGE_STEP_MAX)
            } else if position > high {
                ((position - high) * EDGE_SPEED).min(EDGE_STEP_MAX)
            } else {
                0.0
            }
        };
        (
            axis(x, self.view.x, self.view.width),
            axis(y, self.view.y, self.view.height),
        )
    }

    /// Starts scrolling when a drag has the pointer at the view's edge.
    fn start_edge_scroll(&mut self) -> Task<PdfMessage> {
        let Some((x, y)) = self.edge else {
            return Task::none();
        };
        if self.edge_ticking || self.edge_velocity(x, y) == (0.0, 0.0) {
            return Task::none();
        }
        self.edge_ticking = true;
        Task::perform(
            crate::image::editor::spawn(|| std::thread::sleep(EDGE_TICK)),
            |_| PdfMessage::EdgeScroll,
        )
    }

    /// One step of scrolling at the edge: the view moves, and the drag
    /// with it, as if the pointer had moved over the page by as much.
    fn edge_scroll(&mut self) -> Task<PdfMessage> {
        let Some((x, y)) = self.edge.filter(|_| self.edge_scrolls()) else {
            self.edge = None;
            return Task::none();
        };
        let (dx, dy) = self.edge_velocity(x, y);
        let before = (self.view.x, self.view.y);
        self.scroll_by(dx, dy);
        let (moved_x, moved_y) = (self.view.x - before.0, self.view.y - before.1);
        if moved_x == 0.0 && moved_y == 0.0 {
            return Task::none();
        }
        let point = (x + moved_x, y + moved_y);
        self.edge = Some(point);
        self.drag(point.0, point.1);
        Task::batch([
            self.schedule(),
            self.request_draft(),
            self.start_edge_scroll(),
        ])
    }

    fn follow_view(&mut self) {
        if self.mode == ViewMode::Continuous
            && let Some(page) = self.layout.current_page(&self.view)
        {
            self.current = page;
        }
    }

    /// A scroll to an exact pixel need not produce a ViewChanged event.
    /// Follow relative moves here too. Explicit destinations keep their own
    /// anchor, even when more than one page fits in the window.
    fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll_to(self.view.x + dx, self.view.y + dy);
        self.follow_view();
    }

    fn scroll_to(&mut self, x: f32, y: f32) {
        let x = x.clamp(0.0, (self.layout.content.width - self.view.width).max(0.0));
        let y = y.clamp(
            0.0,
            (self.layout.content.height - self.view.height).max(0.0),
        );
        self.view.x = x;
        self.view.y = y;
        self.requests.push(Request::ScrollTo { x, y });
    }

    fn zoom(&mut self, zoom: Zoom) -> Task<PdfMessage> {
        let center = (self.view.width / 2.0, self.view.height / 2.0);
        let (fit, anchor) = match zoom {
            Zoom::In => (Fit::Zoom(self.layout.zoom * ZOOM_STEP), center),
            Zoom::Out => (Fit::Zoom(self.layout.zoom / ZOOM_STEP), center),
            Zoom::ActualSize => (Fit::Zoom(1.0), center),
            Zoom::FitWidth => (Fit::Width, center),
            Zoom::FitPage => (Fit::Page, center),
            Zoom::By { factor, anchor } => (Fit::Zoom(self.layout.zoom * factor), anchor),
        };
        let before = self
            .layout
            .hit_nearest(self.view.x + anchor.0, self.view.y + anchor.1);
        self.fit = fit;
        self.relayout();
        if let Some((page, point)) = before
            && let Some((x, y)) = self.layout.to_document(page, point)
        {
            self.scroll_to(x - anchor.0, y - anchor.1);
        }
        self.schedule()
    }

    fn go_to(&mut self, page: usize, point: Option<Point>) -> Task<PdfMessage> {
        if page >= self.page_count() {
            if self.growing {
                self.wait_for(Some(page), point);
            }
            return Task::none();
        }
        self.current = page;
        if self.mode != ViewMode::Continuous {
            self.relayout();
        }
        let point = point.unwrap_or_default();
        if let Some((x, y)) = self.layout.to_document(page, point) {
            // Across, only as far as needed to show the target: an outline
            // entry's left edge leaves a page already in view where it is.
            let in_view = x >= self.view.x && x <= self.view.x + self.view.width;
            let x = if point.x > 0.0 && !in_view {
                x - layout::MARGIN
            } else {
                self.view.x
            };
            self.scroll_to(x, y - layout::MARGIN);
        }
        self.schedule()
    }

    fn step_page(&mut self, step: i64) -> Task<PdfMessage> {
        // Two pages steps a pair at a time, from its left page.
        let current = self.current as i64;
        let target = match self.mode {
            ViewMode::TwoPages => current - current % 2 + step * 2,
            _ => current + step,
        };
        let target = target.clamp(0, self.page_count() as i64 - 1) as usize;
        self.go_to(target, None)
    }

    /// Renders what the view needs, cancels what it no longer needs.
    pub fn schedule(&mut self) -> Task<PdfMessage> {
        let mut tasks = Vec::new();
        let painted = self.painted_area();
        let visible = self.layout.visible_pages(&painted);
        let mut wanted_pages: Vec<usize> = visible.clone();
        // Prefetch the pages around the visible ones.
        if let (Some(&first), Some(&last)) = (visible.iter().min(), visible.iter().max()) {
            wanted_pages.extend(first.checked_sub(1));
            wanted_pages.extend((last + 1 < self.page_count()).then_some(last + 1));
        }

        for &page in &wanted_pages {
            tasks.push(self.ensure_display(page));
            tasks.push(self.ensure_markup(page));
            if !self.links.contains_key(&page) && self.links_requested.insert(page) {
                let receiver = self.handle.links(page);
                tasks.push(self.current(receiver, move |result| {
                    PdfMessage::LinksReady(
                        page,
                        result.ok().and_then(Result::ok).unwrap_or_default(),
                    )
                }));
            }
        }

        if !(self.scale_known && self.view_known) {
            return Task::batch(tasks);
        }
        let scale = self.render_scale();
        let mut wanted_tiles = HashSet::new();
        for (order, &page) in visible.iter().enumerate() {
            let Some(display) = self.displays.get(&page).cloned() else {
                continue;
            };
            tasks.push(self.request_preview(page, &display, order as u32));
            tasks.push(self.request_text(page, &display));
            let Some(area) = self.layout.page_area(page) else {
                continue;
            };
            if self.resized_at.is_some() && self.has_stand_ins(page) {
                continue;
            }
            for tile in layout::visible_tiles(&area, &painted, self.device_scale) {
                let key = self.tile_key(page, &tile);
                wanted_tiles.insert(key);
                if let Some(entry) = self.tiles.get_mut(&key) {
                    self.use_clock += 1;
                    entry.2 = self.use_clock;
                    continue;
                }
                if self.tiles_in_flight.contains_key(&key) {
                    continue;
                }
                let ticket = Ticket::new();
                self.tiles_in_flight
                    .insert(key, (ticket.clone(), Instant::now()));
                let receiver =
                    self.pool
                        .render(Arc::clone(&display), scale, tile, 16 + order as u32, ticket);
                tasks.push(self.current(receiver, move |result| {
                    PdfMessage::TileReady(key, result.ok().and_then(Result::ok).map(to_handle))
                }));
            }
        }
        self.tiles_in_flight.retain(|key, (ticket, _)| {
            let keep = wanted_tiles.contains(key);
            if !keep {
                ticket.cancel();
            }
            keep
        });
        self.let_go_of_pages();
        self.active_at = Instant::now();
        tasks.push(self.rest_later());
        Task::batch(tasks)
    }

    /// Checks once the size may have rested.
    fn settle_later(&mut self) -> Task<PdfMessage> {
        let Some(resized) = self.resized_at else {
            return Task::none();
        };
        if self.settle_pending {
            return Task::none();
        }
        self.settle_pending = true;
        let left = RESIZE_SETTLE.saturating_sub(resized.elapsed());
        Task::perform(
            crate::image::editor::spawn(move || std::thread::sleep(left)),
            |_| PdfMessage::SizeSettled,
        )
    }

    /// Whether `page` has tiles at another zoom to stand in.
    fn has_stand_ins(&self, page: usize) -> bool {
        let generation = self.generation(page);
        let scale = scale_key(self.render_scale());
        self.tiles
            .keys()
            .any(|key| key.page == page && key.generation == generation && key.scale != scale)
    }

    fn request_preview(
        &mut self,
        page: usize,
        display: &Arc<dyn PageDisplay>,
        priority: u32,
    ) -> Task<PdfMessage> {
        if self.previews.contains_key(&page) || !self.previews_requested.insert(page) {
            return Task::none();
        }
        let size = display.size();
        let scale = PREVIEW_WIDTH / size.width.max(1.0);
        let (width, height) = apochromatic_pdf::engine::page_pixels(size, scale);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let receiver = self
            .pool
            .render(Arc::clone(display), scale, area, priority, Ticket::new());
        self.current(receiver, move |result| {
            PdfMessage::PreviewReady(
                page,
                result
                    .ok()
                    .and_then(Result::ok)
                    .map(|bitmap| to_handle(bitmap).0),
            )
        })
    }

    fn request_text(&mut self, page: usize, display: &Arc<dyn PageDisplay>) -> Task<PdfMessage> {
        if self.texts.contains_key(&page) || !self.texts_requested.insert(page) {
            return Task::none();
        }
        let receiver = self.pool.text(Arc::clone(display), 8, Ticket::new());
        self.current(receiver, move |result| {
            PdfMessage::TextReady(page, result.ok().and_then(Result::ok).map(Arc::new))
        })
    }

    fn ensure_markup(&mut self, page: usize) -> Task<PdfMessage> {
        if self.markup.contains_key(&page) || !self.markup_requested.insert(page) {
            return Task::none();
        }
        self.request_markup(page)
    }

    fn request_markup(&mut self, page: usize) -> Task<PdfMessage> {
        let receiver = self.handle.markup(page);
        let generation = self.generations.get(&page).copied().unwrap_or(0);
        self.current(receiver, move |result| {
            PdfMessage::MarkupReady(page, generation, result.ok().and_then(Result::ok))
        })
    }

    /// Requests the parsed page, unless it is loaded or on its way.
    fn ensure_display(&mut self, page: usize) -> Task<PdfMessage> {
        if self.displays.contains_key(&page) || !self.displays_requested.insert(page) {
            return Task::none();
        }
        let receiver = self.handle.display(page);
        self.current(receiver, move |result| {
            PdfMessage::DisplayReady(page, result.ok().and_then(Result::ok).map(SharedDisplay))
        })
    }

    /// Requests previews for pages shown as sidebar thumbnails.
    pub fn request_thumbnails(
        &mut self,
        pages: impl IntoIterator<Item = usize>,
    ) -> Task<PdfMessage> {
        let count = self.page_count();
        let pages: Vec<usize> = pages.into_iter().filter(|page| *page < count).collect();
        self.thumbnails_shown = pages.iter().min().copied().zip(pages.iter().max().copied());
        self.let_go_of_pages();
        let mut tasks = Vec::new();
        for page in pages {
            match self.displays.get(&page).cloned() {
                Some(display) => tasks.push(self.request_preview(page, &display, 12)),
                None => {
                    self.thumbnails_waiting.insert(page);
                    tasks.push(self.ensure_display(page));
                }
            }
        }
        Task::batch(tasks)
    }

    /// Evicts least recently used tiles over the budget, keeping those the
    /// view uses now.
    fn evict_tiles(&mut self) {
        if self.tile_bytes <= TILE_BUDGET_BYTES {
            return;
        }
        let mut by_age: Vec<(TileKey, u64, usize)> = self
            .tiles
            .iter()
            .map(|(key, (_, bytes, used))| (*key, *used, *bytes))
            .collect();
        by_age.sort_by_key(|(_, used, _)| *used);
        let scale = scale_key(self.render_scale());
        let visible: HashSet<usize> = self
            .layout
            .visible_pages(&self.painted_area())
            .into_iter()
            .collect();
        let resizing = self.resized_at.is_some();
        for (key, _, bytes) in by_age {
            if self.tile_bytes <= TILE_BUDGET_BYTES * 3 / 4 {
                break;
            }
            if (key.scale == scale || resizing) && visible.contains(&key.page) {
                continue;
            }
            self.tiles.remove(&key);
            self.tile_bytes -= bytes;
        }
    }

    /// Lets go of the pages far from those shown, and of their previews,
    /// half a megabyte each. They are read again when they come near.
    fn let_go_of_pages(&mut self) {
        let mut shown = self.layout.visible_pages(&self.painted_area());
        shown.push(self.current);
        let shown = shown.iter().min().copied().zip(shown.iter().max().copied());
        // Keep two pages to either side ready to reverse direction. Pack
        // older tiles losslessly and unpack only when drawing them again.
        if let Some((first, last)) = shown {
            let near = first.saturating_sub(2)..=last + 2;
            for (key, (tile, ..)) in &mut self.tiles {
                if !near.contains(&key.page) {
                    tile.put_away();
                }
            }
        }
        let ranges = [shown, self.thumbnails_shown];
        // Copying an area or changing an annotation takes its page, however
        // far away that is by then.
        let edited = [
            self.edit.area.map(|(page, _)| page),
            self.edit.selected.as_ref().map(|(page, _)| *page),
        ];
        let keep = |page: usize| {
            edited.contains(&Some(page))
                || ranges.iter().flatten().any(|&(first, last)| {
                    (first.saturating_sub(PAGES_AROUND)..=last + PAGES_AROUND).contains(&page)
                })
        };
        self.let_go_of_text(keep);
        let requested = &mut self.displays_requested;
        self.displays.retain(|&page, _| {
            let keep = keep(page);
            if !keep {
                requested.remove(&page);
            }
            keep
        });
        let (requested, outdated) = (&mut self.previews_requested, &mut self.previews_outdated);
        self.previews.retain(|&page, _| {
            let keep = keep(page);
            if !keep {
                requested.remove(&page);
                outdated.remove(&page);
            }
            keep
        });
    }

    /// The tiles the view shows now, whether they are drawn yet or not.
    fn shown_tiles(&self) -> HashSet<TileKey> {
        let painted = self.painted_area();
        let mut shown = HashSet::new();
        for page in self.layout.visible_pages(&painted) {
            if let Some(area) = self.layout.page_area(page) {
                let tiles = layout::visible_tiles(&area, &painted, self.device_scale);
                shown.extend(tiles.iter().map(|tile| self.tile_key(page, tile)));
            }
        }
        shown
    }

    /// Lets go of every tile out of view. On a page that is not sharp yet
    /// others stand in for the missing ones, so those stay.
    fn let_go_of_tiles(&mut self) {
        let shown = self.shown_tiles();
        let unfinished: HashSet<usize> = shown
            .iter()
            .filter(|key| !self.tiles.contains_key(key))
            .map(|key| key.page)
            .collect();
        self.tiles
            .retain(|key, _| shown.contains(key) || unfinished.contains(&key.page));
        self.tile_bytes = self.tiles.values().map(|(_, bytes, _)| bytes).sum();
    }

    /// How long until the view counts as left alone.
    fn rests_in(&self) -> Duration {
        if self.tiles_in_flight.is_empty() {
            TILES_REST.saturating_sub(self.active_at.elapsed())
        } else {
            TILES_REST
        }
    }

    /// Checks once the view may have been left alone, if there are tiles to
    /// let go of then.
    fn rest_later(&mut self) -> Task<PdfMessage> {
        if self.rest_pending || self.tiles.is_empty() {
            return Task::none();
        }
        let shown = self.shown_tiles();
        if self.tiles.keys().all(|key| shown.contains(key)) {
            return Task::none();
        }
        self.rest_pending = true;
        let left = self.rests_in();
        Task::perform(
            crate::image::editor::spawn(move || std::thread::sleep(left)),
            |_| PdfMessage::Rested,
        )
    }

    // Selection and links.

    fn press(&mut self, x: f32, y: f32, clicks: u8) -> Task<PdfMessage> {
        // Pressing on the selection or the chosen area may start a drag of
        // it, whatever else would happen here.
        if clicks == 1
            && matches!(
                self.edit.tool,
                super::markup::Tool::Select | super::markup::Tool::Area
            )
            && self.edit.text.is_none()
            && !self.press_extends()
            && let Some(drag) = self.drag_out_at(x, y)
        {
            self.edit.drag = Some(drag);
            return Task::none();
        }
        if let Some(task) = self.editing_press(x, y, clicks) {
            return task;
        }
        self.text_press(x, y, clicks)
    }

    fn drag(&mut self, x: f32, y: f32) {
        if self.editing_drag(x, y) {
            return;
        }
        self.text_drag(x, y);
    }

    fn release(&mut self, x: f32, y: f32) -> Task<PdfMessage> {
        if let Some(task) = self.editing_release(x, y) {
            return task;
        }
        let was_click = !self.dragged;
        self.text_release();
        if was_click && let Some(target) = self.link_at(x, y) {
            return match target {
                LinkTarget::Page { index, point } => self.go_to(index, point),
                LinkTarget::Uri(uri) => {
                    self.requests.push(Request::OpenUri(uri));
                    Task::none()
                }
            };
        }
        Task::none()
    }

    pub fn link_at(&self, x: f32, y: f32) -> Option<LinkTarget> {
        let (page, point) = self.layout.hit(x, y)?;
        self.links
            .get(&page)?
            .iter()
            .find(|link| link.bounds.contains(point))
            .map(|link| link.target.clone())
    }

    // Search.

    fn start_search(&mut self, query: String) -> Task<PdfMessage> {
        if let Some(ticket) = self.search.ticket.take() {
            ticket.cancel();
        }
        let generation = self.search.generation + 1;
        self.search = SearchState {
            query: query.clone(),
            generation,
            ..SearchState::default()
        };
        if query.trim().is_empty() {
            return Task::none();
        }
        let ticket = Ticket::new();
        self.search.ticket = Some(ticket.clone());
        let batches = self.handle.find_batches(query, ticket);
        Task::run(batches, move |events| {
            PdfMessage::SearchEvents(generation, events)
        })
    }

    fn search_event(&mut self, generation: u64, event: FindEvent) -> Task<PdfMessage> {
        if generation != self.search.generation {
            return Task::none();
        }
        match event {
            FindEvent::Matches { page, hits } => {
                let first_match = self.search.matches.is_empty() && !hits.is_empty();
                self.search
                    .matches
                    .extend(hits.into_iter().map(|hit| (page, hit)));
                if first_match {
                    self.select_match(0);
                    // Just like Next, the first hit can jump to an uncached
                    // page without a subsequent ViewChanged notification.
                    return self.schedule();
                }
            }
            FindEvent::Finished => self.search.finished = true,
        }
        Task::none()
    }

    fn step_match(&mut self, step: i64) -> Task<PdfMessage> {
        let count = self.search.matches.len() as i64;
        if count == 0 {
            return Task::none();
        }
        let next = self
            .search
            .current
            .map_or(0, |current| (current as i64 + step).rem_euclid(count));
        self.select_match(next as usize);
        self.schedule()
    }

    fn select_match(&mut self, index: usize) {
        self.search.current = Some(index);
        let page = self.search.matches[index].0;
        if self.current != page {
            self.current = page;
            if self.mode != ViewMode::Continuous {
                self.relayout();
            }
        }
        // Show the entire match when it fits, otherwise start at its first line.
        let hit = &self.search.matches[index].1;
        let mut bounds = hit.rest.iter().fold(hit.first, |r, next| r.union(next));
        let scale = layout::points_to_pixels(self.layout.zoom);
        if bounds.width() * scale > self.view.width || bounds.height() * scale > self.view.height {
            bounds = hit.first;
        }
        let Some((x, y)) = self
            .layout
            .to_document(page, Point::new(bounds.x0, bounds.y0))
        else {
            return;
        };
        let width = (bounds.width() * scale).min(self.view.width);
        let height = (bounds.height() * scale).min(self.view.height);
        if !self.view.contains(x, y) || !self.view.contains(x + width, y + height) {
            self.scroll_to(
                x - (self.view.width / 3.0).min(self.view.width - width),
                y - (self.view.height / 3.0).min(self.view.height - height),
            );
        }
    }

    /// All highlights on `page`, with every part of the current match selected.
    pub fn page_matches(&self, page: usize) -> impl Iterator<Item = (Rect, bool)> + '_ {
        let matches = &self.search.matches;
        let start = matches.partition_point(|(p, _)| *p < page);
        matches[start..]
            .iter()
            .take_while(move |(p, _)| *p == page)
            .enumerate()
            .flat_map(move |(i, (_, hit))| {
                let current = self.search.current == Some(start + i);
                hit.rectangles().map(move |rect| (rect, current))
            })
    }
}

fn size_of(area: &Area) -> Size {
    Size::new(area.width, area.height)
}

fn to_handle(bitmap: Bitmap) -> (Handle, usize) {
    let bytes = bitmap.pixels.len();
    (
        Handle::from_rgba(bitmap.width, bitmap.height, bitmap.pixels),
        bytes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use apochromatic_pdf::geometry::Quad;

    pub(super) const PAGE: Size = Size::new(432.0, 648.0);

    /// A viewer of `count` pages with no document behind it.
    pub(super) fn viewer(count: usize) -> PdfViewer {
        struct Nothing;
        impl apochromatic_pdf::engine::Engine for Nothing {
            fn open(
                &self,
                _: &std::path::Path,
            ) -> apochromatic_pdf::engine::Result<Box<dyn apochromatic_pdf::engine::Document>>
            {
                Err(apochromatic_pdf::engine::Error::NoPages)
            }
            fn open_bytes(
                &self,
                _: &[u8],
            ) -> apochromatic_pdf::engine::Result<Box<dyn apochromatic_pdf::engine::Document>>
            {
                Err(apochromatic_pdf::engine::Error::NoPages)
            }
        }
        let (handle, _) = DocumentHandle::open(Arc::new(Nothing), "book".into());
        let info = DocumentInfo {
            page_sizes: vec![PAGE; count],
            page_labels: vec![None; count],
            title: None,
            read_only: true,
            form: Default::default(),
            outline: Vec::new(),
            has_outline: false,
        };
        PdfViewer::new(handle, info, RenderPool::new(1))
    }

    #[test]
    fn search_reports_results_and_completion_without_page_counts() {
        use apochromatic_pdf::mupdf_engine::MupdfEngine;
        use apochromatic_pdf::worker::Opened;
        use iced::futures::StreamExt;
        use iced::futures::executor::block_on;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("practice.pdf");
        std::fs::write(&path, include_bytes!("../../assets/Markup playground.pdf")).unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
        let Ok(Ok(Opened::Ready(info))) = block_on(opened) else {
            panic!("the practice document does not open");
        };
        let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
        for (needle, found) in [("Find a star.", true), ("qxjzx", false)] {
            let task = viewer.start_search(needle.into());
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            let mut events = 0;
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(message @ PdfMessage::SearchEvents(..)) = action
                {
                    events += 1;
                    let _ = viewer.update(message);
                }
            }
            assert_eq!(viewer.search.current.is_some(), found);
            assert!(viewer.search.finished);
            if !found {
                assert_eq!(events, 1, "only the completion needs a redraw");
            }
        }
    }

    #[test]
    fn first_match_requests_the_page_even_when_scrolling_to_exactly_zero() {
        let mut viewer = viewer(20);
        let _ = viewer.go_to(14, None);
        assert!(viewer.view.y > 0.0);
        assert!(!viewer.displays_requested.contains(&0));
        let hit = |page| FindEvent::Matches {
            page,
            hits: vec![SearchHit {
                first: Rect::new(10., 10., 20., 20.),
                rest: Box::default(),
            }],
        };
        viewer.search.generation = 2;
        let _ = viewer.search_event(1, hit(0));
        assert_eq!(viewer.current, 14);
        assert!(!viewer.displays_requested.contains(&0));
        // The window runs only what update returns, so go through it.
        let task = viewer.update(PdfMessage::SearchEvents(2, vec![hit(0)]));
        assert!(task.units() > 0, "the page request was dropped");
        assert_eq!(viewer.view.y, 0.);
        assert_eq!(viewer.current, 0);
        assert!(viewer.displays_requested.contains(&0));
        let _ = viewer.search_event(2, hit(14));
        assert_eq!(viewer.current, 0);
        let _ = viewer.step_match(1);
        assert_eq!(viewer.current, 14);
        let _ = viewer.step_match(1);
        assert_eq!(viewer.current, 0);
    }

    #[test]
    fn search_steps_over_both_lines_of_a_wrapped_match_together() {
        let mut viewer = viewer(3);
        let _ = viewer.update(PdfMessage::SetMode(ViewMode::SinglePage));
        let first = Rect::new(310.0, 250.0, 365.0, 265.0);
        let second = Rect::new(40.0, 270.0, 80.0, 285.0);
        let wrapped = FindEvent::Matches {
            page: 1,
            hits: vec![SearchHit {
                first,
                rest: Box::new([second]),
            }],
        };
        viewer.search.generation = 1;
        let _ = viewer.search_event(0, wrapped.clone());
        assert!(viewer.search.matches.is_empty());
        let _ = viewer.search_event(1, wrapped);
        let _ = viewer.search_event(
            1,
            FindEvent::Matches {
                page: 2,
                hits: vec![SearchHit {
                    first,
                    rest: Box::default(),
                }],
            },
        );
        assert_eq!(viewer.search.matches.len(), 2);
        assert_eq!(viewer.current, 1);
        assert_eq!(
            viewer.page_matches(1).collect::<Vec<_>>(),
            [(first, true), (second, true)]
        );
        let _ = viewer.step_match(1);
        assert_eq!(viewer.current, 2);
        assert!(viewer.page_matches(1).all(|(_, current)| !current));
        assert_eq!(viewer.page_matches(2).collect::<Vec<_>>(), [(first, true)]);
        let _ = viewer.step_match(-1);
        assert_eq!(viewer.current, 1);
        assert_eq!(viewer.search.current, Some(0));
    }

    fn grow(viewer: &mut PdfViewer, sizes: Vec<Size>, finished: bool) {
        let first = viewer.page_count();
        let _ = viewer.update(PdfMessage::Grown(Grown {
            first,
            page_labels: vec![None; sizes.len()],
            page_sizes: sizes,
            changed: Vec::new(),
            finished,
        }));
    }

    #[test]
    fn a_changed_page_is_asked_for_again() {
        let mut viewer = viewer(3);
        let _ = viewer.ensure_display(0);
        let generation = viewer.generation(0);
        let _ = viewer.update(PdfMessage::Grown(Grown {
            first: 3,
            page_sizes: Vec::new(),
            page_labels: Vec::new(),
            changed: vec![0],
            finished: true,
        }));
        assert!(viewer.generation(0) > generation);
        // The answer that was on its way may still show the old page.
        assert!(viewer.displays_late.contains(&0));
        assert!(viewer.displays_requested.contains(&0));
    }

    fn scrolls(viewer: &mut PdfViewer) -> bool {
        viewer
            .take_requests()
            .iter()
            .any(|request| matches!(request, Request::ScrollTo { .. }))
    }

    #[test]
    fn pages_join_without_moving_what_is_read() {
        for mode in [ViewMode::Continuous, ViewMode::SinglePage] {
            let mut viewer = viewer(10);
            let _ = viewer.update(PdfMessage::SetMode(mode));
            let _ = viewer.go_to(4, Some(Point::new(0.0, 100.0)));
            viewer.take_requests();
            let (view, zoom, current) = (viewer.view, viewer.layout.zoom, viewer.current);
            // A wider page further on would change a zoom fitted to all.
            grow(&mut viewer, vec![PAGE, Size::new(900.0, 648.0)], false);
            assert!(viewer.growing);
            assert_eq!(viewer.page_count(), 12);
            assert_eq!((viewer.layout.zoom, viewer.current), (zoom, current));
            let area = viewer.layout.page_area(4).unwrap();
            assert!((viewer.view.y - view.y).abs() < 0.5, "{mode:?}");
            assert!(area.y <= viewer.view.y + viewer.view.height);
            grow(&mut viewer, vec![PAGE], true);
            assert!(!viewer.growing);
        }
    }

    #[test]
    fn whole_pixel_page_keys_change_the_counter_without_a_view_callback() {
        let mut viewer = viewer(20);
        let step = viewer.view.height * 0.9;
        assert_eq!(step.fract(), 0.0);
        for dy in [step, -step] {
            for _ in 0..9 {
                let _ = viewer.update(PdfMessage::ScrollBy { dx: 0.0, dy });
                assert_eq!(
                    Some(viewer.current),
                    viewer.layout.current_page(&viewer.view)
                );
            }
            assert_eq!(viewer.current == 0, dy < 0.0);
        }
        let _ = viewer.update(PdfMessage::SetMode(ViewMode::SinglePage));
        let _ = viewer.go_to(3, None);
        let _ = viewer.update(PdfMessage::ScrollBy { dx: 0.0, dy: step });
        assert_eq!(viewer.current, 3);
    }

    #[test]
    fn a_scroll_under_way_is_left_alone() {
        let mut viewer = viewer(10);
        let _ = viewer.go_to(4, None);
        viewer.take_requests();
        grow(&mut viewer, vec![PAGE; 5], false);
        assert!(!scrolls(&mut viewer));
    }

    #[test]
    fn a_page_asked_for_early_is_shown_once_it_is_there() {
        let mut viewer = viewer(3);
        grow(&mut viewer, Vec::new(), false);
        let _ = viewer.update(PdfMessage::GoTo {
            page: 6,
            point: None,
        });
        assert_eq!(viewer.current, 0);
        grow(&mut viewer, vec![PAGE; 2], false);
        assert_eq!(viewer.current, 0);
        grow(&mut viewer, vec![PAGE; 2], false);
        assert_eq!(viewer.current, 6);

        let _ = viewer.update(PdfMessage::LastPage);
        grow(&mut viewer, vec![PAGE; 5], false);
        grow(&mut viewer, vec![PAGE; 5], true);
        assert_eq!(viewer.current, 16);
    }

    #[test]
    fn scrolling_away_gives_up_the_page_waited_for() {
        let mut viewer = viewer(10);
        grow(&mut viewer, Vec::new(), false);
        let _ = viewer.update(PdfMessage::LastPage);
        let _ = viewer.update(PdfMessage::ScrollBy {
            dx: 0.0,
            dy: -900.0,
        });
        let current = viewer.current;
        grow(&mut viewer, vec![PAGE; 5], true);
        assert_eq!(viewer.current, current);
    }

    struct Blank;
    impl PageDisplay for Blank {
        fn size(&self) -> Size {
            PAGE
        }
        fn render(&self, _: f32, area: PixelRect) -> apochromatic_pdf::engine::Result<Bitmap> {
            Ok(Bitmap {
                width: area.width,
                height: area.height,
                pixels: vec![255; (area.width * area.height * 4) as usize],
            })
        }
        fn text(&self) -> apochromatic_pdf::engine::Result<apochromatic_pdf::text::TextLayout> {
            Err(apochromatic_pdf::engine::Error::NoPages)
        }
        fn search(&self, _: &str) -> apochromatic_pdf::engine::Result<Vec<Quad>> {
            Ok(Vec::new())
        }
    }

    fn picture() -> Handle {
        Handle::from_rgba(1, 1, vec![255; 4])
    }

    /// Reads `page` and draws its preview, as a visit does.
    fn visit(viewer: &mut PdfViewer, page: usize) {
        let _ = viewer.go_to(page, None);
        viewer.displays_requested.insert(page);
        let _ = viewer.update(PdfMessage::DisplayReady(
            page,
            Some(SharedDisplay(Arc::new(Blank))),
        ));
        viewer.previews_requested.insert(page);
        let _ = viewer.update(PdfMessage::PreviewReady(page, Some(picture())));
    }

    #[test]
    fn a_long_copy_parses_each_page_once() {
        let mut viewer = viewer(60);
        (viewer.scale_known, viewer.view_known) = (true, true);
        viewer.selection = Some(across(0, 59));
        let _ = viewer.copy_selection();
        assert!(viewer.copying.is_some() && viewer.displays_requested.contains(&40));
        let page = Some(SharedDisplay(Arc::new(Blank)));
        let _ = viewer.update(PdfMessage::DisplayReady(40, page));
        assert!(!viewer.displays.contains_key(&40), "far from the view");
        assert!(viewer.texts_requested.contains(&40));
        let text = PageText::new(&Default::default(), PAGE);
        let _ = viewer.update(PdfMessage::TextReady(5, Some(Arc::new(text))));
        assert!(!viewer.displays_requested.contains(&40), "asked for again");
    }

    fn across(first: usize, last: usize) -> TextSelection {
        TextSelection {
            anchor: selection::End {
                page: first,
                place: selection::Place::Start,
            },
            focus: selection::End {
                page: last,
                place: selection::Place::End,
            },
            granularity: Granularity::Character,
        }
    }

    /// A tile of `page`, drawn at `scale`.
    fn draw(viewer: &mut PdfViewer, page: usize, scale: u32) -> TileKey {
        let key = TileKey {
            page,
            generation: 0,
            scale,
            x: 0,
            y: 0,
        };
        let _ = viewer.update(PdfMessage::TileReady(key, Some((picture(), 4))));
        key
    }

    #[test]
    fn a_long_read_keeps_only_the_pages_nearby() {
        let mut viewer = viewer(300);
        let text = selection::tests::text(&["A page"]);
        for page in 0..300 {
            visit(&mut viewer, page);
            viewer.texts_requested.insert(page);
            let _ = viewer.update(PdfMessage::TextReady(page, Some(text.clone())));
            assert!(viewer.previews.len() <= 2 * PAGES_AROUND + 4);
            assert!(viewer.displays.len() <= 2 * PAGES_AROUND + 4);
            assert!(viewer.texts.len() <= 2 * PAGES_AROUND + 4);
        }
        assert!(viewer.previews.contains_key(&299));
        assert!(viewer.texts.contains_key(&299));
        assert!(!viewer.previews.contains_key(&0));
        assert!(!viewer.texts.contains_key(&0));
        // They can be asked for again.
        assert!(!viewer.displays_requested.contains(&0));
        assert!(!viewer.previews_requested.contains(&0));
        assert!(!viewer.texts_requested.contains(&0));
        (viewer.scale_known, viewer.view_known) = (true, true);
        visit(&mut viewer, 0);
        assert!(viewer.texts_requested.contains(&0));
    }

    #[test]
    fn selected_and_copied_text_stays_even_when_scrolled_away() {
        let mut viewer = viewer(300);
        viewer.selection = Some(across(0, 2));
        viewer.texts.insert(1, selection::tests::text(&["middle"]));
        visit(&mut viewer, 100);
        assert!(viewer.texts.contains_key(&1));
        let _ = viewer.copy_selection();
        viewer.selection = None;
        visit(&mut viewer, 200);
        assert!(viewer.texts.contains_key(&1));
        for page in [0, 2] {
            let text = selection::tests::text(&["end"]);
            let _ = viewer.update(PdfMessage::TextReady(page, Some(text)));
        }
        assert!(viewer.copying.is_none());
        visit(&mut viewer, 299);
        assert!(!viewer.texts.contains_key(&1));
    }

    #[test]
    fn pages_in_the_sidebar_and_with_a_selection_stay() {
        let mut viewer = viewer(300);
        visit(&mut viewer, 0);
        visit(&mut viewer, 100);
        assert!(viewer.previews.contains_key(&100) && !viewer.previews.contains_key(&0));
        viewer.edit.area = Some((100, Rect::new(0.0, 0.0, 10.0, 10.0)));
        visit(&mut viewer, 200);
        let _ = viewer.request_thumbnails(195..205);
        visit(&mut viewer, 299);
        assert!(viewer.displays.contains_key(&100));
        assert!(viewer.previews.contains_key(&200));
        let _ = viewer.request_thumbnails(0..5);
        assert!(!viewer.previews.contains_key(&200));
    }

    #[test]
    fn a_page_on_its_way_is_not_asked_for_twice() {
        let mut viewer = viewer(300);
        let _ = viewer.ensure_display(0);
        let _ = viewer.go_to(200, None);
        assert!(viewer.displays_requested.contains(&0));
    }

    #[test]
    fn returning_to_an_old_page_keeps_the_same_sharp_pixels() {
        let mut viewer = viewer(60);
        let key = TileKey {
            page: 0,
            generation: 0,
            scale: scale_key(viewer.render_scale()),
            x: 0,
            y: 0,
        };
        let data = [61, 61, 61, 255].repeat(200 * 200);
        let handle = Handle::from_rgba(200, 200, data.clone());
        let _ = viewer.update(PdfMessage::TileReady(key, Some((handle, data.len()))));
        for _ in 0..2 {
            visit(&mut viewer, 35);
            assert!(
                matches!(&viewer.tiles[&key].0, Tile::Packed { image, .. } if image.get().is_none())
            );
            assert_eq!(viewer.tile_bytes, data.len());
            visit(&mut viewer, 0);
            let Some(Handle::Rgba { pixels, .. }) = viewer.tile(&key) else {
                panic!()
            };
            assert_eq!(pixels.as_ref(), data.as_slice());
        }
    }

    #[test]
    fn repeated_tile_results_count_only_the_current_picture() {
        let mut viewer = viewer(2);
        let key = draw(&mut viewer, 0, 1234);
        let _ = viewer.update(PdfMessage::TileReady(key, Some((picture(), 40))));
        assert_eq!(viewer.tile_bytes, 40);
    }

    #[test]
    fn tiles_out_of_view_go_once_the_view_is_left_alone() {
        let mut viewer = viewer(300);
        let _ = viewer.update(PdfMessage::DeviceScale(1.0));
        let (view, insets) = (viewer.view, viewer.bar_insets);
        let _ = viewer.update(PdfMessage::ViewChanged(view, insets));
        let scale = scale_key(viewer.render_scale());
        let far = draw(&mut viewer, 40, scale);
        let shown: Vec<TileKey> = viewer.shown_tiles().into_iter().collect();
        for key in &shown {
            let _ = viewer.update(PdfMessage::TileReady(*key, Some((picture(), 4))));
        }
        let old_zoom = draw(&mut viewer, 0, scale * 2);
        let _ = viewer.schedule();
        assert!(viewer.rest_pending);

        // Still being read: nothing goes, and it is looked at again.
        let _ = viewer.update(PdfMessage::Rested);
        assert!(viewer.tiles.contains_key(&far) && viewer.rest_pending);

        viewer.active_at = Instant::now().checked_sub(TILES_REST).unwrap();
        let _ = viewer.update(PdfMessage::Rested);
        assert!(!viewer.tiles.contains_key(&far) && !viewer.tiles.contains_key(&old_zoom));
        assert!(shown.iter().all(|key| viewer.tiles.contains_key(key)));
        assert_eq!(viewer.tile_bytes, 4 * shown.len());
        assert!(!viewer.rest_pending);
        // Nothing is left to let go of, so nothing waits.
        let _ = viewer.schedule();
        assert!(!viewer.rest_pending);
    }

    #[test]
    fn what_stands_in_for_a_missing_tile_stays() {
        let mut viewer = viewer(3);
        let _ = viewer.update(PdfMessage::DeviceScale(1.0));
        let scale = scale_key(viewer.render_scale());
        let stand_in = draw(&mut viewer, 0, scale * 2);
        viewer.active_at = Instant::now().checked_sub(TILES_REST).unwrap();
        let _ = viewer.update(PdfMessage::Rested);
        assert!(viewer.tiles.contains_key(&stand_in));
        // A tile that never comes does not keep it looking.
        assert!(!viewer.rest_pending);
    }

    #[test]
    fn everything_selected_covers_pages_added_later() {
        let mut viewer = viewer(3);
        viewer.select_all();
        viewer.select_all_pages();
        let _ = viewer.copy_selection();
        grow(&mut viewer, vec![PAGE; 4], true);
        assert_eq!(viewer.selection.unwrap().focus.page, 6);
        assert_eq!(viewer.copying.unwrap().selection.focus.page, 6);
        assert_eq!(viewer.selected_pages.len(), 7);
    }
}
