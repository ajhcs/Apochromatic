//! One PDF document window: opening and unlocking, the toolbar, sidebar,
//! slideshow and printing around the page canvas.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Instant;

use crate::ui::dir::column;
use crate::{column, row};
use apochromatic_pdf::engine::{Engine, Form, LinkTarget, OutlineItem};
use apochromatic_pdf::mupdf_engine::MupdfEngine;
use apochromatic_pdf::reading::Step as Move;
use apochromatic_pdf::worker::{DocumentHandle, DocumentInfo, Opened, RenderPool, flatten};
use apochromatic_store::atomic::{self, Changed, Original};
use apochromatic_store::bookmarks::{self, Bookmark, BookmarkStore};
use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::scrollable::{Direction, Scrollbar, Viewport};
use iced::widget::{Id, container, image, mouse_area, operation, scrollable, space, text_input};
use iced::{Center, Color, Element, Fill, Length, Task};

use super::bench::{self, Bench, Step};
use super::canvas::PageCanvas;
use super::layout::{Fit, ViewMode};
use super::marks;
use super::viewer::editing::EditMessage;
use super::viewer::{Extend, PdfMessage, PdfViewer, Request, TextEdit, Zoom};

mod drag_ui;
mod markup_ui;
mod pages_ui;
use crate::i18n::Describe;
use crate::image::editor::spawn;
use crate::portal;
use crate::shortcuts::Action;
use crate::ui::button::Kind;
use crate::ui::component;
use crate::ui::resize::{self, Drag, Width};
use crate::ui::{self, Icon, Type, icon, style};
pub use markup_ui::{LoadedSignature, Menu, SignatureTab};
pub use pages_ui::{ExportMessage, PageAction};

const SIDEBAR_WIDTH: Width = Width::new(264.0, 248.0, 480.0);
/// Sidebar width not taken by a thumbnail: margins, frame and scrollbar.
const THUMBNAIL_INSET: f32 = 64.0;
const THUMBNAIL_SPACING: f32 = 41.0;
const LINE_SCROLL: f32 = 48.0;
/// How long the outline waits for the first page at most.
const OUTLINE_WAITS: std::time::Duration = std::time::Duration::from_millis(500);
/// Quiet time after an edit before the document is written.
const AUTOSAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(1500);
/// How long a comment may take to save before the window says so.
const COMMENT_SLOW: std::time::Duration = std::time::Duration::from_millis(500);

/// Why edits cannot go into the PDF they were made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    Changed,
    Missing,
    /// What a save made does not open.
    Unreadable,
}

impl From<Changed> for Conflict {
    fn from(changed: Changed) -> Self {
        match changed {
            Changed::Modified => Self::Changed,
            Changed::Missing => Self::Missing,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SaveError {
    reason: String,
    conflict: Option<Conflict>,
    /// The reason says where another version is that is not in place.
    aside: bool,
}

/// Saves the edits as a new file in the folder of `path`, under the first
/// free name.
fn write_copy(path: &std::path::Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = crate::fl!("pdf-copy-name", name = stem.as_ref());
    // Without the direction marks right to left languages place around
    // values.
    let name = name.replace(['\u{2068}', '\u{2069}'], "");
    let mut number = 1;
    loop {
        let target = path.with_file_name(match number {
            1 => format!("{name}.pdf"),
            _ => format!("{name} {number}.pdf"),
        });
        match atomic::create(&target, bytes, path) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn write_document(
    path: &std::path::Path,
    bytes: &[u8],
    keep_original: bool,
    original: &mut Original,
) -> Result<(), String> {
    // Also before keeping a version, which has to be the one opened.
    original.check(path).map_err(|error| error.to_string())?;
    if keep_original
        && let Some(store) = apochromatic_store::versions::VersionStore::default_location()
    {
        store
            .keep_if(path, || original.check(path))
            .map_err(|error| crate::fl!("pdf-keep-original-failed", error = error.to_string()))?;
    }
    original
        .replace(path, bytes)
        .map_err(|error| error.to_string())
}

fn lock(original: &Mutex<Original>) -> std::sync::MutexGuard<'_, Original> {
    original.lock().unwrap_or_else(PoisonError::into_inner)
}

fn engine() -> Arc<dyn Engine> {
    static ENGINE: OnceLock<Arc<dyn Engine>> = OnceLock::new();
    Arc::clone(ENGINE.get_or_init(|| Arc::new(MupdfEngine)))
}

fn render_pool() -> Arc<RenderPool> {
    // Its threads go with the last document: each holds 100 KB and more.
    static POOL: Mutex<Weak<RenderPool>> = Mutex::new(Weak::new());
    let mut shared = POOL.lock().unwrap_or_else(PoisonError::into_inner);
    shared.upgrade().unwrap_or_else(|| {
        let pool = RenderPool::new(RenderPool::default_threads());
        *shared = Arc::downgrade(&pool);
        pool
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    Main,
    Markup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sidebar {
    Thumbnails,
    Contents,
    Notes,
    Bookmarks,
}

enum State {
    Opening(DocumentHandle),
    Locked {
        handle: DocumentHandle,
        password: String,
        wrong: bool,
    },
    Ready(Box<PdfViewer>),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum Message {
    Opened(Result<Opened, String>),
    /// The toolbar's Edit source button, for a web page.
    ShowSource,
    PasswordChanged(String),
    SubmitPassword,
    Unlocked(Result<Option<DocumentInfo>, String>),
    Viewer(PdfMessage),
    ShowSidebar(Option<Sidebar>),
    ThumbnailsScrolled(Viewport),
    PageInputChanged(String),
    PageInputSubmitted,
    ModeSelected(ModeChoice),
    ToggleBookmark(usize),
    /// Time to read the outline.
    OutlineDue,
    OutlineLoaded(Vec<OutlineItem>),
    BenchIdleDone,
    Print,
    PrintFinished(Result<(), String>),
    OpenUriFinished(Result<(), String>),
    DismissNotice,
    /// The comment sent off then may still be on its way.
    CommentSlow(Instant),
    SidebarResized(Drag),
    InspectorResized(Drag),
    AutosaveDue(u64),
    Saved(u64, Result<(), SaveError>),
    RetrySave,
    SaveCopy,
    CopySaved(u64, Result<PathBuf, String>),
    DiscardChanges(bool),
    RetryReview,
    DismissReview(bool),
    ToggleMarkupBar,
    Overflow(Option<Bar>),
    Menu(Option<Menu>),
    Edit(EditMessage),
    NotesLoaded(Vec<(usize, Vec<apochromatic_pdf::annotation::Annotation>)>),
    ShowAnnotation(usize, String),
    SignaturesLoaded(Vec<LoadedSignature>),
    PlaceSignature(usize),
    RemoveSignature(usize),
    NewSignature,
    SignatureTab(SignatureTab),
    SignatureStroke(Vec<(f32, f32)>),
    ClearSignature,
    SignatureText(String),
    SignaturePenWidth(f32),
    SignatureInk([u8; 3]),
    SignatureDescription(String),
    ChooseSignatureImage,
    SignatureImageChosen(Result<Vec<PathBuf>, String>),
    SignatureImageMade(Result<Vec<u8>, String>),
    SaveSignature,
    SignatureSaved(Result<(), String>),
    CancelSignature,
    PageAction(PageAction),
    PagesCopied(usize, Result<Vec<u8>, String>),
    InsertChosen(Result<Vec<PathBuf>, String>),
    InsertRead(Result<Vec<Vec<u8>>, String>),
    ThumbnailPressed(usize),
    ThumbnailsMoved(iced::Point),
    ThumbnailsLeft,
    /// The mouse button was let go anywhere in the window.
    ThumbnailsReleased,
    Export(ExportMessage),
    ConfirmRedactions(bool),
    /// Copies every mark, as instructions for a model.
    CopyMarks,
    CopyAfterEdit,
    /// Their message and how many there are.
    MarksCopied((u64, u64), Result<(String, usize), String>),
    DroppedPdfs(drag_ui::PdfDropChoice),
    /// An image annotation let go over the sidebar, rendered: where among
    /// the pages it goes, its page and id, and whether it moves there.
    AnnotationRendered(
        Result<apochromatic_pdf::engine::Bitmap, String>,
        usize,
        usize,
        String,
        bool,
    ),
    ApplyRedactions,
    /// Turns floating, auto-hiding toolbars on or off; the app handles it.
    ToggleFloatingBars,
    /// Opens the settings window; the app handles it.
    OpenSettings,
    /// The toolbar's open button; the app shows the file dialog.
    Open,
    /// The toolbar's full screen and close buttons, where the window
    /// manager draws no title bar; the app handles them.
    ToggleFullscreen,
    CloseWindow,
    ToggleInspector,
    MetadataLoaded(apochromatic_pdf::engine::Metadata),
    /// What the clipboard held when Paste was pressed.
    Pasted(Result<crate::paste::Clip, String>),
    /// Clipboard text, read without wl-clipboard.
    PastedText(Option<String>),
    /// An area dragged out of the document, rendered.
    AreaDragReady(Result<apochromatic_pdf::engine::Bitmap, String>),
    /// Pages dragged out of the window, as a PDF.
    PagesDragReady(Vec<usize>, u64, Result<Vec<u8>, String>),
    /// The specific insertion and write that complete a cross-window move.
    MoveInserted(iced::window::Id, drag_ui::OutgoingPages, Box<PdfMessage>),
    MoveSaved(iced::window::Id, drag_ui::OutgoingPages, u64),
    /// An image file dropped on a page, decoded, and where it goes.
    DroppedImage(Option<apochromatic_pdf::engine::Bitmap>, Option<(f32, f32)>),
}

/// Messages that would change the document, which a read only one ignores,
/// whatever sent them.
fn edits(message: &Message) -> bool {
    match message {
        Message::ToggleMarkupBar
        | Message::Edit(_)
        | Message::InsertChosen(_)
        | Message::InsertRead(_)
        | Message::Pasted(_)
        | Message::PastedText(_)
        | Message::DroppedImage(..)
        | Message::DroppedPdfs(_)
        | Message::AnnotationRendered(..)
        | Message::ConfirmRedactions(_)
        | Message::ApplyRedactions
        | Message::AutosaveDue(_) => true,
        Message::PageAction(action) => action.edits(),
        _ => false,
    }
}

/// Changes the app applies to the window itself, files it opens, or, for
/// an image's markup, a picture for the image window's sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    EnterFullscreen,
    LeaveFullscreen,
    Quit,
    Open(Vec<PathBuf>),
    ToSidebar(apochromatic_pdf::engine::Bitmap),
    PagesMoved(iced::window::Id, drag_ui::OutgoingPages),
    /// Show the text the pages are made of, in the text editor.
    ShowSource,
    /// The same, because there are no pages to show.
    NoPages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeChoice(pub ViewMode);

impl ModeChoice {
    fn label(self) -> String {
        match self.0 {
            ViewMode::Continuous => crate::fl!("pdf-view-continuous"),
            ViewMode::SinglePage => crate::fl!("pdf-view-single-page"),
            ViewMode::TwoPages => crate::fl!("pdf-view-two-pages"),
        }
    }

    fn icon(self) -> Icon {
        match self.0 {
            ViewMode::Continuous => Icon::ViewDay,
            ViewMode::SinglePage => Icon::Draft,
            ViewMode::TwoPages => Icon::TwoPager,
        }
    }
}

const MODES: [ModeChoice; 3] = [
    ModeChoice(ViewMode::Continuous),
    ModeChoice(ViewMode::SinglePage),
    ModeChoice(ViewMode::TwoPages),
];

pub struct PdfWindow {
    pub path: PathBuf,
    state: State,
    sidebar: Option<Sidebar>,
    sidebar_width: Width,
    canvas_id: Id,
    search_id: Id,
    thumbnails_id: Id,
    /// Scroll offset and height of the thumbnail list.
    thumbnails_view: (f32, f32),
    page_input_id: Id,
    page_input: Option<String>,
    /// View mode and fit to restore after a slideshow.
    slideshow: Option<(ViewMode, Fit)>,
    /// Physical pixels per logical one, once the window has said.
    device_scale: Option<f32>,
    bookmarks: Vec<Bookmark>,
    outline_loaded: bool,
    /// Whether the outline has yet to be asked for, once the first page is on
    /// screen: laying out a long one would hold the page up.
    outline_waits: bool,
    bench: Option<Bench>,
    notice: Option<String>,
    /// What the last save failed with, until the next one begins.
    save_failed: Option<String>,
    effects: Vec<Effect>,
    save_generation: u64,
    saved_generation: u64,
    saving: usize,
    // A close or quit may arrive before the worker has returned the
    // annotation it just added. Finish that edit and save before closing.
    waiting_to_close: Option<bool>,
    failed_close: Option<String>,
    /// The version of the file the edits belong to.
    original: Arc<Mutex<Original>>,
    /// Why the edits need a file of their own, while the window asks.
    conflict: Option<Conflict>,
    /// The reader put that off. Until the window closes a notice will do.
    conflict_seen: bool,
    copying: bool,
    copy_error: Option<String>,
    /// When the comment being saved was sent off. The viewer ignores
    /// clicks and edits until it is done.
    comment_since: Option<Instant>,
    review_issue: Option<String>,
    /// When to save, while a timer runs for it.
    autosave_due: Option<Instant>,
    original_kept: bool,
    markup_bar: bool,
    menu: Option<Menu>,
    /// The toolbar whose "More" menu is open.
    overflow: Option<Bar>,
    /// The toolbar last put the search bar in its "More" menu.
    search_in_more: Cell<bool>,
    signatures: Vec<LoadedSignature>,
    signature_dialog: Option<markup_ui::SignatureDialog>,
    notes: Vec<(usize, Vec<apochromatic_pdf::annotation::Annotation>)>,
    notes_loading: markup_ui::NotesLoading,
    text_editor_id: Id,
    field_input_id: Id,
    modifiers: Modifiers,
    thumbnail_drag: Option<pages_ui::ThumbnailDrag>,
    /// Whether the page thumbnails were clicked last, so Delete, Ctrl+C
    /// and Ctrl+A act on pages.
    pages_focus: bool,
    export_dialog: Option<pages_ui::ExportDialog>,
    redact_confirm: bool,
    /// PDFs dropped on the page, waiting for the answer to whether they
    /// join this document or open on their own.
    dropped_pdfs: Option<Vec<PathBuf>>,
    /// Where among the pages the pointer is over the thumbnails, while it
    /// is; or, for an image's markup, `Some` while it is over the image
    /// window's sidebar.
    pointer_over_sidebar: Option<usize>,
    /// Whether the pointer is over the window, for floating toolbars.
    pointer_inside: bool,
    /// The inspector panel, with the document information once loaded.
    inspector: Option<Option<apochromatic_pdf::engine::Metadata>>,
    inspector_width: Width,
    /// Whether the window is full screen, for the toolbar's button.
    fullscreen: bool,
    /// Marking up an image: the document is a page made from the image,
    /// never saved, shown inside the image window with the markup bar.
    image_mode: bool,
    /// The document can only be looked at, as a presentation: every edit
    /// is hidden or ignored, and the file is never written.
    read_only: bool,
    /// The file is text, which the user can turn to: a web page.
    has_source: bool,
    /// Show the entire practice sheet on its first layout.
    fit_page_on_open: bool,
    /// For image markup: the zoom and point to show first, handed to the
    /// viewer once the document is open.
    start_view: Option<(f32, (f32, f32))>,
    /// Where the page canvas and the page thumbnails were drawn, for
    /// placing drops.
    canvas_bounds: std::cell::Cell<iced::Rectangle>,
    thumbnails_bounds: std::cell::Cell<iced::Rectangle>,
    /// Pages being dragged out of the window.
    outgoing_pages: Option<drag_ui::OutgoingPages>,
    /// A drag started since the app last asked.
    drag_started: bool,
    /// Where the next inserted pages go, instead of after the selection.
    insert_at: Option<usize>,
    /// Where among the thumbnails something dragged over them would go.
    drop_hover: Option<usize>,
}

/// What an image window shows of a PDF window marking up its image.
pub struct MarkupParts<'a> {
    pub canvas: Element<'a, Message>,
    pub bar: Option<Element<'a, Message>>,
    /// Dialogs and notices, over the whole window.
    pub overlay: Element<'a, Message>,
}

/// What became of a save the app did not live to finish.
#[cfg(any(windows, target_os = "linux"))]
fn recovery_notice(done: &apochromatic_store::journal::Recovered) -> String {
    let names = done.aside.iter().filter_map(|file| file.file_name());
    let names: Vec<_> = names.map(|name| name.to_string_lossy()).collect();
    if names.is_empty() {
        crate::fl!("pdf-save-finished")
    } else {
        crate::fl!("pdf-save-aside", names = names.join(", "))
    }
}

impl PdfWindow {
    /// The notice showing, if any.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Clears the notice if it is still `text`. That a comment is still
    /// being saved shows for as long as it is true.
    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice.as_deref() == Some(text) {
            self.notice = self
                .comment_slow()
                .then(|| crate::fl!("markup-comment-saving"));
        }
    }

    fn comment_slow(&self) -> bool {
        self.comment_since
            .is_some_and(|since| since.elapsed() >= COMMENT_SLOW)
    }

    pub fn open(path: PathBuf) -> (Self, Task<Message>) {
        let (handle, opened) = DocumentHandle::open(engine(), path.clone());
        let original = handle.original();
        let window = Self {
            path,
            state: State::Opening(handle),
            sidebar: None,
            sidebar_width: SIDEBAR_WIDTH,
            canvas_id: Id::unique(),
            search_id: Id::unique(),
            thumbnails_id: Id::unique(),
            thumbnails_view: (0.0, 600.0),
            page_input_id: Id::unique(),
            page_input: None,
            slideshow: None,
            device_scale: None,
            bookmarks: Vec::new(),
            outline_loaded: false,
            outline_waits: false,
            bench: Bench::from_env(),
            notice: None,
            save_failed: None,
            effects: Vec::new(),
            save_generation: 0,
            saved_generation: 0,
            saving: 0,
            waiting_to_close: None,
            failed_close: None,
            original,
            conflict: None,
            conflict_seen: false,
            copying: false,
            copy_error: None,
            comment_since: None,
            review_issue: None,
            autosave_due: None,
            original_kept: false,
            markup_bar: false,
            menu: None,
            overflow: None,
            search_in_more: Cell::new(false),
            signatures: Vec::new(),
            signature_dialog: None,
            notes: Vec::new(),
            notes_loading: Default::default(),
            text_editor_id: Id::unique(),
            field_input_id: Id::unique(),
            modifiers: Modifiers::default(),
            thumbnail_drag: None,
            pages_focus: false,
            export_dialog: None,
            redact_confirm: false,
            dropped_pdfs: None,
            pointer_over_sidebar: None,
            pointer_inside: true,
            inspector: None,
            inspector_width: component::SIDE_SHEET_RESIZE,
            fullscreen: false,
            image_mode: false,
            read_only: false,
            has_source: false,
            fit_page_on_open: false,
            start_view: None,
            canvas_bounds: std::cell::Cell::default(),
            thumbnails_bounds: std::cell::Cell::default(),
            outgoing_pages: None,
            drag_started: false,
            insert_at: None,
            drop_hover: None,
        };
        let task = Task::perform(opened, |result| {
            Message::Opened(flatten(result).map_err(|error| error.describe()))
        });
        (window, task)
    }

    /// Request a full-page view before the practice document has loaded.
    pub fn prepare_practice(&mut self) {
        self.fit_page_on_open = true;
    }

    /// A window for marking up an image, from `path`, a PDF made of it
    /// with `apochromatic_pdf::image_document`. It shows one page fitted to the
    /// view with the markup bar, and never writes the file.
    pub fn open_image_markup(path: PathBuf) -> (Self, Task<Message>) {
        let (mut window, task) = Self::open(path);
        window.image_mode = true;
        window.markup_bar = true;
        (window, task)
    }

    /// Shows the page at `zoom` with the point at `fraction` of its size in
    /// the middle, instead of fitting it, once the document is open.
    pub fn start_at(&mut self, zoom: f32, fraction: (f32, f32)) {
        self.start_view = Some((zoom, fraction));
    }

    /// The zoom and the point of the page in the middle of the view, as
    /// fractions of its size, unless the page is fitted to the view.
    pub fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        match &self.state {
            State::Ready(viewer) => viewer.zoomed_center(),
            _ => None,
        }
    }

    /// Whether the page has any annotations.
    pub fn has_annotations(&self) -> bool {
        match &self.state {
            State::Ready(viewer) => viewer
                .markup
                .values()
                .any(|markup| !markup.annotations.is_empty()),
            _ => false,
        }
    }

    /// The sidebar tab shown, if the sidebar is open.
    pub fn sidebar(&self) -> Option<Sidebar> {
        self.sidebar
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub fn inspector_shown(&self) -> bool {
        self.inspector.is_some()
    }

    /// The document, once open.
    pub fn document(&self) -> Option<&DocumentHandle> {
        match &self.state {
            State::Ready(viewer) => Some(&viewer.handle),
            _ => None,
        }
    }

    /// Counts changes to the document, to tell whether any came after a
    /// point in time.
    pub fn edits(&self) -> u64 {
        self.save_generation
    }

    /// The zoom, in view pixels per page point.
    pub fn zoom(&self) -> Option<f32> {
        match &self.state {
            State::Ready(viewer) => Some(viewer.layout.zoom),
            _ => None,
        }
    }

    /// Whether an edit can be undone, and redone.
    pub fn can_undo(&self) -> (bool, bool) {
        match &self.state {
            State::Ready(viewer) => (viewer.edit.can_undo(), viewer.edit.history.can_redo()),
            _ => (false, false),
        }
    }

    /// Whether the page is fitted to the view.
    pub fn fits_page(&self) -> bool {
        matches!(&self.state, State::Ready(viewer) if viewer.fit == Fit::Page)
    }

    /// Zooms to `zoom` around the middle of the view.
    pub fn zoom_to(&mut self, zoom: f32) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let factor = zoom / viewer.layout.zoom.max(1e-3);
        let anchor = (viewer.view.width / 2.0, viewer.view.height / 2.0);
        self.viewer_update(PdfMessage::Zoom(Zoom::By { factor, anchor }))
    }

    pub fn markup_bar_shown(&self) -> bool {
        self.markup_bar
    }

    /// The canvas, markup bar and dialogs, for an image window to place.
    pub fn markup_parts(&self) -> Option<MarkupParts<'_>> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let full = || Element::from(space().width(Fill).height(Fill));
        let overlay = if self.signature_dialog.is_some() {
            self.signature_dialog_view(full())
        } else if let Some(notice) = &self.notice {
            component::snackbar_above_bar(full(), notice, Message::DismissNotice, self.markup_bar)
        } else {
            space().into()
        };
        Some(MarkupParts {
            canvas: self.canvas(viewer, None),
            bar: self.markup_bar.then(|| self.markup_toolbar(viewer)),
            overlay,
        })
    }

    /// Whether menus or dialogs opened from the markup bar are open, so a
    /// floating bar stays.
    pub fn holds_bars(&self) -> bool {
        self.menu.is_some() || self.overflow.is_some() || self.signature_dialog.is_some()
    }

    pub fn title(&self) -> Option<String> {
        match &self.state {
            State::Ready(viewer) => viewer.info.title.clone(),
            _ => None,
        }
    }

    /// Offers the text the pages are made of.
    pub fn offer_source(&mut self) {
        self.has_source = true;
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
    }

    /// Whether floating toolbars show: while the pointer is over the
    /// window, or something opened from them is still open.
    fn bars_shown(&self) -> bool {
        self.pointer_inside
            || self.menu.is_some()
            || self.overflow.is_some()
            || self.export_dialog.is_some()
            || self.redact_confirm
            || self.signature_dialog.is_some()
    }

    /// Whether thumbnails are being pressed or dragged, so the app sends
    /// the button's release wherever it happens.
    pub fn wants_release(&self) -> bool {
        self.thumbnail_drag.is_some()
    }

    pub fn in_slideshow(&self) -> bool {
        self.slideshow.is_some()
    }

    /// Whether a benchmark wants a message on every frame.
    pub fn wants_frames(&self) -> bool {
        self.bench.as_ref().is_some_and(Bench::is_driving)
    }

    pub fn bench_frame(&mut self, now: std::time::Instant) -> Task<Message> {
        let Some(step) = self.bench.as_mut().and_then(|bench| bench.frame(now)) else {
            return Task::none();
        };
        match step {
            Step::ScrollBy(dy) => self.viewer_update(PdfMessage::ScrollBy { dx: 0.0, dy }),
            Step::Zoom(factor) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let anchor = (viewer.view.width / 2.0, viewer.view.height / 2.0);
                self.viewer_update(PdfMessage::Zoom(Zoom::By { factor, anchor }))
            }
            Step::Finish => {
                if let (Some(bench), State::Ready(viewer)) = (&self.bench, &self.state) {
                    let latencies: Vec<_> = viewer.tile_latencies.iter().copied().collect();
                    eprintln!("{}", bench.report(&latencies));
                }
                self.effects.push(Effect::Quit);
                Task::none()
            }
        }
    }

    pub fn set_device_scale(&mut self, scale: f32) -> Task<Message> {
        self.device_scale = Some(scale);
        self.viewer_update(PdfMessage::DeviceScale(scale))
    }

    /// Has the pages in view read, before it is known how large to draw them.
    fn load_pages(&mut self) -> Task<Message> {
        match &mut self.state {
            State::Ready(viewer) => viewer.schedule().map(Message::Viewer),
            _ => Task::none(),
        }
    }

    fn viewer_update(&mut self, message: PdfMessage) -> Task<Message> {
        if let Some(task) = self.image_to_panel(&message) {
            return task;
        }
        if let PdfMessage::Pan { dx, dy } = message {
            return operation::scroll_by(
                self.canvas_id.clone(),
                scrollable::AbsoluteOffset { x: dx, y: dy },
            );
        }
        // The page canvas does not see the pointer over the image window's
        // sidebar, so while an image annotation moves on an image's markup
        // the app reports where the pointer is.
        if self.image_mode
            && matches!(
                message,
                PdfMessage::Drag { .. } | PdfMessage::Release { .. }
            )
        {
            crate::drag::watch_pointer(
                matches!(message, PdfMessage::Drag { .. }) && self.moving_image(),
            );
        }
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        if matches!(message, PdfMessage::Press { .. }) {
            self.pages_focus = false;
        }
        if viewer.edit.tool == super::markup::Tool::Comment
            && matches!(
                message,
                PdfMessage::Press { .. }
                    | PdfMessage::Editing(EditMessage::SetTool(_) | EditMessage::Deselect)
            )
            && self
                .notice
                .as_ref()
                .is_some_and(|notice| *notice == crate::fl!("markup-comments-help"))
        {
            self.notice = None;
        }
        let saving = viewer.edit.comments.busy();
        let ignored = saving
            && match &message {
                PdfMessage::Press { .. } => true,
                PdfMessage::Editing(edit) => edit.is_input(),
                _ => false,
            };
        let answered = matches!(message, PdfMessage::Secured(_));
        let page_before = viewer.current;
        let editor = |viewer: &PdfViewer| {
            viewer
                .edit
                .text
                .as_ref()
                .filter(|entry| entry.destination(&viewer.edit).is_some())
                .map(|entry| entry.annotation.id.clone())
        };
        let text_before = editor(viewer);
        let field_before = viewer.edit.field.as_ref().map(|field| field.field.id);
        let mut task = viewer.update(message).map(Message::Viewer);
        if self.outline_waits && viewer.is_shown() {
            task = Task::batch([task, Task::done(Message::OutlineDue)]);
        }
        let State::Ready(viewer) = &mut self.state else {
            return task;
        };
        let mut focus = Vec::new();
        let still_saving = viewer.edit.comments.busy();
        if viewer.edit.text.is_some() && text_before != editor(viewer) {
            let id = self.text_editor_id.clone();
            focus.push(if saving && !still_saving {
                // The draft of a failed save comes back unasked. What is
                // being typed elsewhere by now must not go into it.
                iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::count(),
                )
                .then(move |count| match count.focused {
                    Some(_) => Task::none(),
                    None => operation::focus(id.clone()),
                })
            } else {
                operation::focus(id)
            });
        }
        let field_after = viewer.edit.field.as_ref().map(|field| field.field.id);
        if field_after.is_some() && field_after != field_before {
            focus.push(operation::focus(self.field_input_id.clone()));
            focus.push(operation::select_all(self.field_input_id.clone()));
        }
        let task = Task::batch(std::iter::once(task).chain(focus));
        // Moving elsewhere in the document leaves the chosen pages behind.
        if viewer.current != page_before && !viewer.selected_pages.contains(&viewer.current) {
            viewer.selected_pages.clear();
        }
        let requests = viewer.take_requests();
        let page_changed = viewer.current != page_before;
        if answered {
            self.dismiss_notice(&crate::fl!("markup-preparing"));
        }
        let mut slow = Task::none();
        if still_saving && !saving {
            let since = Instant::now();
            self.comment_since = Some(since);
            slow = Task::perform(spawn(|| std::thread::sleep(COMMENT_SLOW)), move |_| {
                Message::CommentSlow(since)
            });
        } else if saving && !still_saving {
            self.comment_since = None;
            self.dismiss_notice(&crate::fl!("markup-comment-saving"));
        } else if ignored && self.comment_slow() {
            self.notice = Some(crate::fl!("markup-comment-saving"));
        }
        let follow = if page_changed {
            self.follow_thumbnail()
        } else {
            Task::none()
        };
        Task::batch(
            [task, slow]
                .into_iter()
                .chain(
                    requests
                        .into_iter()
                        .map(|request| self.perform_request(request)),
                )
                .chain(std::iter::once(follow)),
        )
    }

    fn thumbnail_width(&self) -> f32 {
        (self.sidebar_width.value - THUMBNAIL_INSET).max(1.0)
    }

    /// Scrolls the thumbnail list so the current page's thumbnail is in view.
    fn follow_thumbnail(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.sidebar != Some(Sidebar::Thumbnails) {
            return Task::none();
        }
        let heights = viewer
            .info
            .page_sizes
            .iter()
            .map(|size| thumbnail_height(size, self.thumbnail_width()) + THUMBNAIL_SPACING);
        let top: f32 = heights.clone().take(viewer.current).sum();
        let height = heights.clone().nth(viewer.current).unwrap_or(0.0);
        let (offset, visible) = self.thumbnails_view;
        if top >= offset && top + height <= offset + visible {
            return Task::none();
        }
        let target = (top - (visible - height) / 2.0).max(0.0);
        self.thumbnails_view.0 = target;
        operation::scroll_to(
            self.thumbnails_id.clone(),
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(target),
            },
        )
    }

    fn perform_request(&mut self, request: Request) -> Task<Message> {
        match request {
            Request::ScrollTo { x, y } => operation::scroll_to(
                self.canvas_id.clone(),
                scrollable::AbsoluteOffset {
                    x: Some(x),
                    y: Some(y),
                },
            ),
            Request::OpenUri(uri) => Task::perform(portal::open_uri(uri), Message::OpenUriFinished),
            Request::Changed if !self.may_write() => {
                self.save_generation += 1;
                self.load_notes()
            }
            Request::Changed => {
                let notes = self.load_notes();
                self.save_generation += 1;
                // Marking a long document makes thousands of changes, so
                // they share one timer.
                let due = Instant::now() + AUTOSAVE_DELAY;
                if self.autosave_due.replace(due).is_some() {
                    return notes;
                }
                Task::batch([notes, self.autosave_later(due)])
            }
            Request::Notice(notice) => {
                // A failed edit must leave its explanation and any recovered
                // draft on screen even if Close followed the edit at once.
                self.waiting_to_close = None;
                self.notice = Some(notice);
                Task::none()
            }
            Request::DragOut(out) => self.drag_out(out),
            Request::PagesAdded { finished } => {
                let (offset, height) = self.thumbnails_view;
                let thumbnails = self.thumbnails_for(offset, height);
                let State::Ready(viewer) = &self.state else {
                    return thumbnails;
                };
                if !finished {
                    return thumbnails;
                }
                let outline = Task::perform(viewer.handle.outline(), |result| {
                    Message::OutlineLoaded(flatten(result).unwrap_or_default())
                });
                Task::batch([thumbnails, outline])
            }
            Request::PagesChanged => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let outline = viewer.handle.outline();
                let (offset, height) = self.thumbnails_view;
                Task::batch([
                    Task::perform(outline, |result| {
                        Message::OutlineLoaded(flatten(result).unwrap_or_default())
                    }),
                    self.thumbnails_for(offset, height),
                    self.follow_thumbnail(),
                ])
            }
        }
    }

    /// Whether the file may be written. A presentation's never is, and an
    /// image's markup lives in a copy that is not kept.
    fn may_write(&self) -> bool {
        !self.image_mode && !self.read_only
    }

    /// Returns work that must finish before the app can close this window.
    /// A nonempty comment draft needs its own explicit Save or Cancel.
    pub fn before_close(&mut self, quitting: bool) -> Option<Task<Message>> {
        if !self.may_write() {
            return None;
        }
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        if viewer.edit.has_draft() {
            self.waiting_to_close = None;
            self.notice = Some(crate::fl!("markup-finish-comment"));
            return Some(Task::none());
        }
        if self.saving != 0
            || viewer.edit.awaiting_changes()
            || self.failed_close.is_some()
            || self.conflict.is_some()
        {
            self.waiting_to_close = Some(quitting);
            return Some(Task::none());
        }
        if let Some(error) = viewer.edit.comments.save_error() {
            self.review_issue = Some(error);
            self.waiting_to_close = Some(quitting);
            return Some(Task::none());
        }
        let save = self.flush()?;
        self.waiting_to_close = Some(quitting);
        Some(save)
    }

    pub fn resume_close(&mut self) -> Option<bool> {
        if self.saving != 0
            || self.failed_close.is_some()
            || self.conflict.is_some()
            || self.review_issue.is_some()
            || matches!(&self.state, State::Ready(viewer) if viewer.edit.awaiting_changes())
        {
            return None;
        }
        self.waiting_to_close.take()
    }

    /// Saves edits the autosave has not written yet, for a closing window.
    pub fn flush(&mut self) -> Option<Task<Message>> {
        (self.may_write() && self.save_generation > self.saved_generation).then(|| {
            let generation = self.save_generation;
            self.autosave(generation)
        })
    }

    /// Waits for the time to save the changes made so far.
    fn autosave_later(&self, due: Instant) -> Task<Message> {
        let generation = self.save_generation;
        let wait = due.saturating_duration_since(Instant::now());
        Task::perform(spawn(move || std::thread::sleep(wait)), move |_| {
            Message::AutosaveDue(generation)
        })
    }

    /// Writes the document with its edits in place, keeping the original
    /// as a version the first time.
    fn autosave(&mut self, generation: u64) -> Task<Message> {
        if !self.may_write()
            || generation != self.save_generation
            || generation <= self.saved_generation
        {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let path = self.path.clone();
        let keep_original = !self.original_kept;
        self.saving += 1;
        let check = viewer.edit.comments.check_review();
        let saved = viewer.edit.comments.after_save(viewer.page_count());
        let original = Arc::clone(&self.original);
        let confirm = {
            let (path, original) = (path.clone(), Arc::clone(&original));
            move || {
                let same = lock(&original).check(&path);
                same.map_err(|error| error.to_string())
            }
        };
        let write = {
            let original = Arc::clone(&original);
            move |bytes: &[u8]| {
                check()?;
                write_document(&path, bytes, keep_original, &mut lock(&original))?;
                if let Some(update_review) = saved {
                    update_review();
                }
                Ok(())
            }
        };
        let receiver = viewer
            .handle
            .save_confirmed(Box::new(write), Box::new(confirm));
        // If this one fails too, that is news, to be shown for its full time.
        if let Some(failed) = self.save_failed.take() {
            self.dismiss_notice(&failed);
        }
        Task::perform(
            async move {
                match receiver.await {
                    Ok(result) => result.map_err(|error| SaveError {
                        reason: error.describe(),
                        conflict: match error {
                            apochromatic_pdf::engine::Error::SavedUnreadable => {
                                Some(Conflict::Unreadable)
                            }
                            _ => lock(&original).changed().map(Conflict::from),
                        },
                        aside: lock(&original).set_aside(),
                    }),
                    Err(_) => Err(SaveError {
                        reason: crate::fl!("pdf-document-closed"),
                        conflict: None,
                        aside: false,
                    }),
                }
            },
            move |result| Message::Saved(generation, result),
        )
    }

    /// Saves the edits beside the original.
    fn save_copy(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.copying
            || self.saving != 0
            || (self.conflict.is_none() && self.failed_close.is_none())
        {
            return Task::none();
        }
        // The copy has to have everything, and this window closes after it.
        let unfinished = if viewer.edit.has_draft() {
            Some(crate::fl!("markup-finish-comment"))
        } else if viewer.edit.awaiting_changes() {
            Some(crate::fl!("image-mark-up-wait"))
        } else {
            None
        };
        if unfinished.is_some() {
            self.conflict = None;
            self.failed_close = None;
            self.waiting_to_close = None;
            self.notice = unfinished;
            return Task::none();
        }
        self.copying = true;
        self.copy_error = None;
        let generation = self.save_generation;
        let path = self.path.clone();
        let (name, named) = std::sync::mpsc::channel();
        let receiver = viewer.handle.save_copy(Box::new(move |bytes| {
            let _ = name.send(write_copy(&path, bytes)?);
            Ok(())
        }));
        Task::perform(receiver, move |result| {
            let copy = flatten(result)
                .map_err(|error| error.describe())
                .and_then(|()| named.recv().map_err(|_| crate::fl!("pdf-document-closed")));
            Message::CopySaved(generation, copy)
        })
    }

    fn copy_saved(&mut self, generation: u64, result: Result<PathBuf, String>) {
        self.copying = false;
        let copy = match result {
            Ok(copy) => copy,
            Err(error) => {
                self.copy_error = Some(crate::fl!("pdf-save-failed", error = error));
                return;
            }
        };
        let conflict = self.conflict.take();
        self.failed_close = None;
        let complete = generation == self.save_generation
            && matches!(&self.state, State::Ready(viewer)
                if !viewer.edit.has_draft() && !viewer.edit.awaiting_changes());
        if complete {
            self.saved_generation = generation;
        } else {
            self.waiting_to_close = None;
        }
        if !complete || conflict == Some(Conflict::Unreadable) {
            let name = copy.file_name().unwrap_or_default().to_string_lossy();
            self.notice = Some(crate::fl!("pages-export-done", name = name.as_ref()));
        } else if self.waiting_to_close.is_none() {
            // Go on in the copy. Here every save would meet the same
            // conflict and make another one.
            self.effects.push(Effect::Open(vec![copy]));
            self.waiting_to_close = Some(false);
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if self.read_only && edits(&message) {
            return Task::none();
        }
        if matches!(
            message,
            Message::Pasted(_) | Message::PastedText(_) | Message::DroppedImage(..)
        ) && matches!(&self.state, State::Ready(viewer) if viewer.edit.commenting())
        {
            // No document paste while choosing where a comment belongs,
            // even for a clipboard reply that was already on its way.
            return Task::none();
        }
        match message {
            Message::Opened(Ok(Opened::Ready(info))) => self.ready(info),
            Message::Opened(Ok(Opened::NeedsPassword)) => {
                if let State::Opening(handle) = &self.state {
                    self.state = State::Locked {
                        handle: handle.clone(),
                        password: String::new(),
                        wrong: false,
                    };
                }
                Task::none()
            }
            Message::Opened(Err(error)) => {
                if self.has_source {
                    self.effects.push(Effect::NoPages);
                }
                self.state = State::Failed(error);
                Task::none()
            }
            Message::PasswordChanged(value) => {
                if let State::Locked { password, .. } = &mut self.state {
                    *password = value;
                }
                Task::none()
            }
            Message::SubmitPassword => match &self.state {
                State::Locked {
                    handle, password, ..
                } => {
                    let receiver = handle.authenticate(password.clone());
                    Task::perform(receiver, |result| {
                        Message::Unlocked(flatten(result).map_err(|error| error.describe()))
                    })
                }
                _ => Task::none(),
            },
            Message::Unlocked(Ok(Some(info))) => self.ready(info),
            Message::Unlocked(Ok(None)) => {
                if let State::Locked {
                    wrong, password, ..
                } = &mut self.state
                {
                    *wrong = true;
                    password.clear();
                }
                Task::none()
            }
            Message::Unlocked(Err(error)) => {
                self.state = State::Failed(error);
                Task::none()
            }
            Message::Viewer(message) => self.viewer_update(message),
            Message::ShowSidebar(sidebar) => {
                self.sidebar = sidebar;
                self.thumbnails_view = (0.0, self.thumbnails_view.1);
                Task::batch([
                    self.thumbnails_for(0.0, 1000.0),
                    self.follow_thumbnail(),
                    self.load_notes(),
                ])
            }
            Message::ThumbnailsScrolled(viewport) => {
                let offset = viewport.absolute_offset().y;
                self.thumbnails_view = (offset, viewport.bounds().height);
                self.thumbnails_for(offset, viewport.bounds().height)
            }
            Message::PageInputChanged(value) => {
                self.page_input = Some(value);
                Task::none()
            }
            Message::PageInputSubmitted => {
                let input = self.page_input.take().unwrap_or_default();
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let go_to = match resolve_page(&input, viewer) {
                    Some(page) => self.viewer_update(PdfMessage::GoTo { page, point: None }),
                    None => Task::none(),
                };
                // Hand the keyboard back to the document so shortcuts work.
                let unfocus = iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
                Task::batch([go_to, unfocus])
            }
            Message::ModeSelected(ModeChoice(mode)) => {
                self.viewer_update(PdfMessage::SetMode(mode))
            }
            Message::BenchIdleDone => {
                let Some(bench) = &mut self.bench else {
                    return Task::none();
                };
                bench.idle_finished();
                // Any change starts the redraws that drive the run.
                self.viewer_update(PdfMessage::ScrollBy { dx: 0.0, dy: 1.0 })
            }
            Message::OutlineDue => self.load_outline(),
            Message::OutlineLoaded(outline) => {
                // Give back scratch memory from opening the document, even
                // when page one is the only page the reader ever visits.
                #[cfg(all(target_os = "linux", target_env = "gnu"))]
                if !self.outline_loaded && !self.image_mode {
                    crate::rest::heap::trim_later();
                }
                // A document still being laid out loads its outline again,
                // which must not bring back a sidebar closed since.
                let again = std::mem::replace(&mut self.outline_loaded, true) && self.read_only;
                if let State::Ready(viewer) = &mut self.state {
                    let slides = viewer.info.form == Form::Slides;
                    if viewer.info.has_outline {
                        // It is open since the document is, or closed by
                        // the reader. Nothing to show closes it.
                        if outline.is_empty()
                            && !again
                            && !slides
                            && self.sidebar == Some(Sidebar::Contents)
                        {
                            self.sidebar = None;
                        }
                    } else if !outline.is_empty() && self.sidebar.is_none() && !again && !slides {
                        self.sidebar = Some(Sidebar::Contents);
                    }
                    viewer.info.outline = outline;
                }
                Task::none()
            }
            Message::ToggleBookmark(page) => {
                self.toggle_bookmark(page);
                Task::none()
            }
            Message::ShowSource => {
                self.effects.push(Effect::ShowSource);
                Task::none()
            }
            Message::Print if self.read_only => self.print_deck(),
            Message::Print => {
                let path = self.path.clone();
                let title = self
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let print = Task::perform(portal::print(path, title), Message::PrintFinished);
                // The file is printed, so edits not yet saved go in first.
                match self.flush() {
                    Some(save) => save.chain(print),
                    None => print,
                }
            }
            Message::AutosaveDue(_) if self.waiting_to_close.is_some() => {
                self.autosave_due = None;
                Task::none()
            }
            Message::AutosaveDue(generation) => match self.autosave_due.take() {
                // More was changed since, which starts the wait again.
                Some(due) if generation != self.save_generation => {
                    self.autosave_due = Some(due);
                    self.autosave_later(due)
                }
                _ => self.autosave(generation),
            },
            Message::Pasted(result) => self.pasted(result),
            Message::AreaDragReady(result) => self.area_drag_ready(result),
            Message::PagesDragReady(pages, generation, result) => {
                self.pages_drag_ready(pages, generation, result)
            }
            Message::MoveInserted(source, pages, inserted) => {
                self.save_move(source, pages, *inserted)
            }
            Message::MoveSaved(source, pages, generation) => {
                let task = self.update(Message::Saved(generation, Ok(())));
                if pages.local {
                    self.notice = Some(crate::fl!("pages-local-copy"));
                }
                self.effects.push(Effect::PagesMoved(source, pages));
                task
            }
            Message::DroppedImage(image, at) => self.dropped_image(image, at),
            Message::PastedText(Some(text)) if !text.trim().is_empty() => {
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, None)))
            }
            Message::PastedText(_) => {
                self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
                Task::none()
            }
            Message::RetryReview => {
                if let State::Ready(viewer) = &self.state {
                    self.review_issue = viewer.edit.comments.check_review()().err();
                }
                Task::none()
            }
            Message::DismissReview(close) => {
                if self.review_issue.take().is_some() && close && self.waiting_to_close.is_some() {
                    if let State::Ready(viewer) = &mut self.state {
                        viewer.edit.comments.detach();
                    }
                } else {
                    self.waiting_to_close = None;
                }
                Task::none()
            }
            Message::DiscardChanges(discard) => {
                if self.copying {
                    return Task::none();
                }
                self.copy_error = None;
                let conflict = self.conflict.take();
                if (self.failed_close.take().is_some() || conflict.is_some()) && discard {
                    self.saved_generation = self.save_generation;
                } else {
                    self.waiting_to_close = None;
                    if conflict.is_some() {
                        self.conflict_seen = true;
                        self.notice = Some(crate::fl!("pdf-conflict-waiting"));
                    }
                }
                Task::none()
            }
            Message::RetrySave => {
                if self.copying || self.saving != 0 || self.conflict.is_some() {
                    return Task::none();
                }
                let Some(quitting) = self.waiting_to_close else {
                    return Task::none();
                };
                if self.failed_close.take().is_none() {
                    return Task::none();
                }
                self.copy_error = None;
                self.before_close(quitting).unwrap_or_else(Task::none)
            }
            Message::SaveCopy => self.save_copy(),
            Message::CopySaved(generation, result) => {
                self.copy_saved(generation, result);
                Task::none()
            }
            Message::Saved(generation, result) => {
                self.saving = self.saving.saturating_sub(1);
                match result {
                    Ok(()) => {
                        self.original_kept = true;
                        self.saved_generation = self.saved_generation.max(generation);
                        self.conflict_seen = false;
                        if let State::Ready(viewer) = &self.state
                            && let Some(error) = viewer.edit.comments.save_error()
                        {
                            self.review_issue = Some(error);
                        }
                    }
                    Err(SaveError {
                        conflict: Some(conflict),
                        reason,
                        aside,
                    }) => {
                        if aside {
                            self.copy_error = Some(reason);
                        }
                        if aside || self.waiting_to_close.is_some() || !self.conflict_seen {
                            self.conflict = Some(conflict);
                        } else {
                            self.save_failed = Some(crate::fl!("pdf-conflict-waiting"));
                            self.notice = self.save_failed.clone();
                        }
                    }
                    Err(SaveError { reason: error, .. }) => {
                        if let State::Ready(viewer) = &self.state
                            && let Some(reason) = viewer.edit.comments.save_error()
                        {
                            self.review_issue = Some(reason);
                            return Task::none();
                        }
                        let notice = crate::fl!("pdf-save-failed", error = error);
                        if self.waiting_to_close.is_some() {
                            self.failed_close = Some(notice);
                        } else {
                            self.save_failed = Some(notice);
                            self.notice = self.save_failed.clone();
                        }
                    }
                }
                Task::none()
            }
            Message::SidebarResized(drag) => {
                self.sidebar_width.drag(drag);
                if drag != Drag::Ended {
                    return Task::none();
                }
                // Thumbnail heights follow the width, so the list moved.
                let (offset, height) = self.thumbnails_view;
                Task::batch([self.follow_thumbnail(), self.thumbnails_for(offset, height)])
            }
            Message::InspectorResized(drag) => {
                self.inspector_width.drag_left_edge(drag);
                Task::none()
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::CommentSlow(since) => {
                if self.comment_since == Some(since) && self.notice.is_none() {
                    self.notice = Some(crate::fl!("markup-comment-saving"));
                }
                Task::none()
            }
            Message::Overflow(bar) => {
                self.overflow = bar;
                Task::none()
            }
            Message::ToggleMarkupBar
            | Message::Menu(_)
            | Message::Edit(_)
            | Message::NotesLoaded(_)
            | Message::ShowAnnotation(..)
            | Message::SignaturesLoaded(_)
            | Message::PlaceSignature(_)
            | Message::RemoveSignature(_)
            | Message::NewSignature
            | Message::SignatureTab(_)
            | Message::SignatureStroke(_)
            | Message::ClearSignature
            | Message::SignatureText(_)
            | Message::SignaturePenWidth(_)
            | Message::SignatureInk(_)
            | Message::SignatureDescription(_)
            | Message::ChooseSignatureImage
            | Message::SignatureImageChosen(_)
            | Message::SignatureImageMade(_)
            | Message::SaveSignature
            | Message::SignatureSaved(_)
            | Message::CancelSignature => self.markup_update(message),
            Message::PageAction(action) => self.page_action(action),
            Message::PagesCopied(count, result) => {
                self.pages_copied(count, result);
                Task::none()
            }
            Message::InsertChosen(Ok(paths)) => self.insert_files(paths),
            Message::InsertChosen(Err(error)) => {
                self.notice = Some(crate::fl!("pdf-file-dialog-failed", error = error));
                Task::none()
            }
            Message::InsertRead(result) => self.insert_read(result),
            Message::ThumbnailPressed(page) => self.thumbnail_pressed(page),
            Message::ThumbnailsMoved(point) => {
                self.thumbnails_moved(point.y);
                self.pointer_over_sidebar = self.drop_gap(point.y);
                if self.moving_image() {
                    self.drop_hover = self.pointer_over_sidebar;
                }
                Task::none()
            }
            Message::ThumbnailsLeft => {
                self.pointer_over_sidebar = None;
                if self.moving_image() {
                    self.drop_hover = None;
                }
                Task::none()
            }
            Message::ThumbnailsReleased => self.thumbnails_released(),
            Message::Export(message) => self.export_update(message),
            Message::CopyMarks => self.copy_marks(),
            Message::CopyAfterEdit => {
                if matches!(&self.state, State::Ready(viewer) if viewer.edit.text.is_none()) {
                    return self.copy_marks();
                }
                Task::none()
            }
            Message::MarksCopied(revision, copied) => {
                if !matches!(&self.state, State::Ready(viewer)
                    if !viewer.edit.awaiting_changes() && !viewer.edit.has_draft()
                    && (self.save_generation, viewer.edit.comments.revision) == revision)
                {
                    self.notice = Some(crate::fl!("markup-copy-pending"));
                    return Task::none();
                }
                let (task, notice) = match copied {
                    Ok((_, 0)) => (Task::none(), crate::fl!("markup-no-marks")),
                    Ok((message, count)) => (
                        iced::clipboard::write(message),
                        crate::fl!("markup-marks-copied", count = count),
                    ),
                    Err(error) => (Task::none(), error),
                };
                self.notice = Some(notice);
                task
            }
            Message::ConfirmRedactions(show) => {
                if show {
                    self.confirm_redactions();
                } else {
                    self.redact_confirm = false;
                }
                Task::none()
            }
            Message::ApplyRedactions => self.apply_redactions(),
            Message::DroppedPdfs(choice) => self.dropped_pdfs_choice(choice),
            Message::AnnotationRendered(result, gap, page, id, moving) => {
                self.annotation_rendered(result, gap, page, id, moving)
            }
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow => Task::none(),
            Message::ToggleInspector => self.toggle_inspector(),
            Message::MetadataLoaded(metadata) => {
                if let Some(inspector) = self.inspector.as_mut() {
                    *inspector = Some(metadata);
                }
                Task::none()
            }
            Message::PrintFinished(result) | Message::OpenUriFinished(result) => {
                self.notice = result.err();
                Task::none()
            }
        }
    }

    /// Asks for the outline, the first time.
    fn load_outline(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if !std::mem::take(&mut self.outline_waits) {
            return Task::none();
        }
        Task::perform(viewer.handle.outline(), |result| {
            Message::OutlineLoaded(flatten(result).unwrap_or_default())
        })
    }

    fn ready(&mut self, info: DocumentInfo) -> Task<Message> {
        let handle = match &self.state {
            State::Opening(handle) | State::Locked { handle, .. } => handle.clone(),
            _ => return Task::none(),
        };
        if info.page_sizes.is_empty() {
            self.state = State::Failed(crate::fl!("pdf-no-pages"));
            return Task::none();
        }
        self.read_only = info.read_only;
        let form = info.form;
        if form == Form::Slides {
            // A deck shows its slides, one at a time, not a table of
            // contents.
            self.sidebar = Some(Sidebar::Thumbnails);
        } else if info.has_outline && self.sidebar.is_none() {
            // Open before the first page is drawn, which would otherwise
            // move over and change its size once the outline is read.
            self.sidebar = Some(Sidebar::Contents);
        }
        if let Some(store) = bookmarks::default_path() {
            self.bookmarks = BookmarkStore::load_from(&store).get(&self.path).to_vec();
        }
        self.outline_waits = true;
        // A page that takes long, or cannot be shown, does not keep the
        // outline away.
        let outline = if info.has_outline {
            Task::perform(
                crate::image::editor::spawn(|| std::thread::sleep(OUTLINE_WAITS)),
                |_| Message::OutlineDue,
            )
        } else {
            Task::done(Message::OutlineDue)
        };
        let growth = if info.read_only {
            Task::run(handle.growth(info.page_sizes.len()), |grown| {
                Message::Viewer(PdfMessage::Grown(grown))
            })
        } else {
            Task::none()
        };
        let mut viewer = PdfViewer::new(handle, info, render_pool());
        viewer.edit.flat = self.image_mode;
        if self.image_mode {
            viewer.edit.comments.destination = Some(super::viewer::editing::Destination::Pdf);
        } else if !self.read_only {
            let pages = viewer.page_count();
            if let Some(error) = viewer.edit.comments.open(&self.path, pages) {
                self.notice = Some(error);
            }
        }
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(done) = apochromatic_store::journal::recovered(&self.path) {
            let before = self.notice.take().map(|notice| notice + "\n");
            self.notice = Some(before.unwrap_or_default() + &recovery_notice(&done));
        }
        self.state = State::Ready(Box::new(viewer));
        let scale = self.device_scale;
        let bench = match &mut self.bench {
            Some(bench) => {
                bench.start_idle();
                Task::perform(async { std::thread::sleep(bench::IDLE) }, |()| {
                    Message::BenchIdleDone
                })
            }
            None => Task::none(),
        };
        let initial_view = if self.image_mode {
            let task = Task::batch([
                self.viewer_update(PdfMessage::SetMode(ViewMode::SinglePage)),
                self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
            ]);
            if let State::Ready(viewer) = &mut self.state {
                viewer.pending_view = self.start_view.take();
            }
            task
        } else if form == Form::Slides {
            Task::batch([
                self.viewer_update(PdfMessage::SetMode(ViewMode::SinglePage)),
                self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
            ])
        } else if std::mem::take(&mut self.fit_page_on_open) || form == Form::Book {
            self.viewer_update(PdfMessage::Zoom(Zoom::FitPage))
        } else {
            Task::none()
        };
        Task::batch([
            match scale {
                Some(scale) => self.viewer_update(PdfMessage::DeviceScale(scale)),
                None => self.load_pages(),
            },
            self.thumbnails_for(0.0, 1000.0),
            outline,
            growth,
            bench,
            initial_view,
        ])
    }

    /// Prints a presentation: its slides go to a private PDF the print
    /// dialog reads, which is removed once the dialog is done.
    fn print_deck(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let title = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file = tempfile::Builder::new()
            .prefix("apochromatic-print-")
            .suffix(".pdf")
            .tempfile();
        let file = match file {
            Ok(file) => file,
            Err(error) => {
                self.notice = Some(crate::fl!("print-failed", error = error.to_string()));
                return Task::none();
            }
        };
        let target = file.path().to_owned();
        let written = viewer.handle.export(
            apochromatic_pdf::engine::ExportOptions::default(),
            Box::new(move |bytes| {
                std::fs::write(&target, bytes).map_err(|error| error.to_string())
            }),
        );
        Task::perform(
            async move {
                flatten(written.await)
                    .map_err(|error| crate::fl!("print-failed", error = error.describe()))?;
                let result = portal::print(file.path().to_owned(), title).await;
                drop(file);
                result
            },
            Message::PrintFinished,
        )
    }

    fn thumbnails_for(&mut self, offset: f32, height: f32) -> Task<Message> {
        if self.sidebar != Some(Sidebar::Thumbnails) {
            return Task::none();
        }
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        let width = (self.sidebar_width.value - THUMBNAIL_INSET).max(1.0);
        let sizes = viewer.info.page_sizes.clone();
        let mut y = 0.0;
        let mut pages = Vec::new();
        for (index, size) in sizes.iter().enumerate() {
            let item_height = thumbnail_height(size, width) + THUMBNAIL_SPACING;
            if y + item_height >= offset - 200.0 && y <= offset + height + 200.0 {
                pages.push(index);
            }
            y += item_height;
        }
        viewer.request_thumbnails(pages).map(Message::Viewer)
    }

    /// Handles a shortcut meant for this window. Returns `None` for actions
    /// that it does not handle.
    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if self.read_only
            && matches!(
                action,
                Action::RotateLeft
                    | Action::RotateRight
                    | Action::Crop
                    | Action::Paste
                    | Action::ShowMarkup
                    | Action::Comment
                    | Action::Undo
                    | Action::Redo
            )
        {
            return None;
        }
        // Marking up an image, the image window handles everything but
        // editing the markup.
        if self.image_mode
            && !matches!(
                action,
                Action::Undo
                    | Action::Redo
                    | Action::Paste
                    | Action::Escape
                    | Action::ShowMarkup
                    | Action::ZoomIn
                    | Action::ZoomOut
                    | Action::ActualSize
                    | Action::ZoomToFit
            )
        {
            return None;
        }
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let task = match action {
            Action::Copy if self.pages_focus => self.page_action(PageAction::Copy),
            Action::Paste if viewer.edit.commenting() => Task::none(),
            Action::Paste => self.paste(),
            Action::SelectAll if self.pages_focus => self.page_action(PageAction::SelectAll),
            Action::RotateLeft => self.page_action(PageAction::RotateLeft),
            Action::RotateRight => self.page_action(PageAction::RotateRight),
            Action::Crop => self.page_action(PageAction::Crop),
            Action::Export => self.page_action(PageAction::Export),
            Action::Inspector => self.toggle_inspector(),
            Action::Escape if self.review_issue.is_some() => {
                self.update(Message::DismissReview(false))
            }
            Action::Escape if self.failed_close.is_some() || self.conflict.is_some() => {
                self.update(Message::DiscardChanges(false))
            }
            Action::Escape if self.export_dialog.is_some() => {
                self.export_dialog = None;
                Task::none()
            }
            Action::Escape if self.redact_confirm => {
                self.redact_confirm = false;
                Task::none()
            }
            Action::Copy => match viewer.copy_area() {
                Some(task) => task.map(Message::Viewer),
                None => viewer.copy_selection().map(Message::Viewer),
            },
            Action::SelectAll => {
                viewer.select_all();
                Task::none()
            }
            Action::Find => {
                if self.search_in_more.get() {
                    self.overflow = Some(Bar::Main);
                }
                operation::focus(self.search_id.clone())
            }
            Action::FindNext => self.viewer_update(PdfMessage::NextMatch),
            Action::FindPrevious => self.viewer_update(PdfMessage::PreviousMatch),
            Action::ZoomIn => self.viewer_update(PdfMessage::Zoom(Zoom::In)),
            Action::ZoomOut => self.viewer_update(PdfMessage::Zoom(Zoom::Out)),
            Action::ActualSize => self.viewer_update(PdfMessage::Zoom(Zoom::ActualSize)),
            Action::ZoomToFit => self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
            Action::HideSidebar => self.update(Message::ShowSidebar(None)),
            Action::Thumbnails => self.update(Message::ShowSidebar(Some(Sidebar::Thumbnails))),
            Action::Contents => self.update(Message::ShowSidebar(Some(Sidebar::Contents))),
            Action::BookmarksSidebar => self.update(Message::ShowSidebar(Some(Sidebar::Bookmarks))),
            Action::NotesSidebar => self.update(Message::ShowSidebar(Some(Sidebar::Notes))),
            Action::ShowMarkup => self.update(Message::ToggleMarkupBar),
            Action::Comment
                if self.slideshow.is_none()
                    && viewer.edit.text.is_none()
                    && viewer.edit.field.is_none() =>
            {
                self.update(Message::Edit(EditMessage::SetTool(
                    super::markup::Tool::Comment,
                )))
            }
            Action::CopyMarks => self.copy_marks(),
            Action::Undo
                if viewer.edit.can_undo()
                    && (viewer.edit.text.as_ref()).is_none_or(TextEdit::is_untouched) =>
            {
                self.update(Message::Edit(EditMessage::Undo))
            }
            Action::Redo if viewer.edit.history.can_redo() && viewer.edit.text.is_none() => {
                self.update(Message::Edit(EditMessage::Redo))
            }
            Action::ToggleBookmark => {
                let page = viewer.current;
                self.update(Message::ToggleBookmark(page))
            }
            Action::GoToPage => {
                self.page_input = Some(String::new());
                Task::batch([
                    operation::focus(self.page_input_id.clone()),
                    operation::select_all(self.page_input_id.clone()),
                ])
            }
            Action::NextPage => self.viewer_update(PdfMessage::NextPage),
            Action::PreviousPage => self.viewer_update(PdfMessage::PreviousPage),
            Action::FirstPage => self.viewer_update(PdfMessage::GoTo {
                page: 0,
                point: None,
            }),
            Action::LastPage => self.viewer_update(PdfMessage::LastPage),
            Action::Print => self.update(Message::Print),
            Action::Slideshow => self.toggle_slideshow(),
            Action::Escape if self.slideshow.is_some() => self.toggle_slideshow(),
            Action::Escape if self.signature_dialog.is_some() => {
                self.update(Message::CancelSignature)
            }
            Action::Escape if self.menu.is_some() => self.update(Message::Menu(None)),
            Action::Escape if self.overflow.is_some() => self.update(Message::Overflow(None)),
            Action::Escape
                if viewer.edit.text.as_ref().is_some_and(|entry| {
                    entry.annotation.kind != apochromatic_pdf::annotation::Kind::FreeText
                }) =>
            {
                self.update(Message::Edit(EditMessage::CancelText))
            }
            Action::Escape
                if viewer.edit.text.is_some()
                    || viewer.edit.field.is_some()
                    || viewer.edit.choice.is_some()
                    || viewer.edit.selected.is_some()
                    || viewer.edit.tool != super::markup::Tool::Select =>
            {
                self.update(Message::Edit(EditMessage::Deselect))
            }
            Action::Escape => {
                let cancelled = viewer.cancel_marks() | viewer.cancel_copy();
                if viewer.selection.take().is_none() && !cancelled {
                    return None;
                }
                Task::none()
            }
            _ => return None,
        };
        Some(task)
    }

    /// Pastes what the clipboard holds, whatever tool is chosen: an image
    /// or text onto the current page, or pages copied in Apochromatic after the
    /// selected page. Pages go first once their thumbnails were clicked.
    fn paste(&mut self) -> Task<Message> {
        if self.pages_focus && !self.image_mode && pages_ui::has_copied_pages() {
            return self.page_action(PageAction::Paste);
        }
        Task::perform(spawn(crate::paste::read), |result| {
            Message::Pasted(result.unwrap_or_else(|_| Err(crate::fl!("pdf-pasting-stopped"))))
        })
    }

    fn pasted(&mut self, result: Result<crate::paste::Clip, String>) -> Task<Message> {
        use crate::paste::Clip;
        match result {
            Ok(Clip::Image(image)) => self.viewer_update(PdfMessage::Editing(
                EditMessage::PasteImage(Arc::new(image), None),
            )),
            Ok(Clip::Text(text)) => {
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, None)))
            }
            Ok(Clip::Pages | Clip::Nothing) if !self.image_mode && pages_ui::has_copied_pages() => {
                self.page_action(PageAction::Paste)
            }
            Ok(_) => {
                self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
                Task::none()
            }
            // Without wl-clipboard, text still comes through iced.
            Err(_) => iced::clipboard::read().map(Message::PastedText),
        }
    }

    /// Adds or removes a bookmark, rereading the file first so other windows'
    /// changes are kept.
    fn toggle_bookmark(&mut self, page: usize) {
        let State::Ready(viewer) = &self.state else {
            return;
        };
        let title = bookmark_title(viewer, page);
        let Some(store_path) = bookmarks::default_path() else {
            self.notice = Some(crate::fl!("pdf-bookmarks-no-home"));
            return;
        };
        let mut store = BookmarkStore::load_from(&store_path);
        store.toggle(&self.path, page, title);
        self.bookmarks = store.get(&self.path).to_vec();
        self.notice = store
            .save_to(&store_path)
            .err()
            .map(|error| crate::fl!("pdf-bookmarks-save-failed", error = error.to_string()));
    }

    fn toggle_slideshow(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        match self.slideshow.take() {
            Some((mode, fit)) => {
                self.effects.push(Effect::LeaveFullscreen);
                let zoom = match fit {
                    Fit::Width => Zoom::FitWidth,
                    Fit::Page => Zoom::FitPage,
                    Fit::Zoom(zoom) => Zoom::By {
                        factor: zoom / viewer.layout.zoom,
                        anchor: (0.0, 0.0),
                    },
                };
                Task::batch([
                    self.viewer_update(PdfMessage::SetMode(mode)),
                    self.viewer_update(PdfMessage::Zoom(zoom)),
                ])
            }
            None => {
                self.slideshow = Some((viewer.mode, viewer.fit));
                self.effects.push(Effect::EnterFullscreen);
                Task::batch([
                    self.viewer_update(PdfMessage::SetMode(ViewMode::SinglePage)),
                    self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
                ])
            }
        }
    }

    /// Navigation keys without modifiers, and those that extend the text
    /// selection with Shift.
    pub fn key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        // In particular, Space must not turn the page under a storage choice.
        if viewer.edit.commenting() {
            return Some(Task::none());
        }
        // A notation keeps its keys, and slides change with the arrows.
        if modifiers.shift()
            && self.slideshow.is_none()
            && !self.image_mode
            && viewer.can_extend()
            && let Some(how) = extends(key, modifiers)
        {
            return Some(self.viewer_update(PdfMessage::Extend(how)));
        }
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        let deletes = matches!(key.as_ref(), Key::Named(Named::Delete | Named::Backspace));
        if deletes && viewer.edit.selected.is_some() && viewer.edit.text.is_none() {
            return Some(self.update(Message::Edit(EditMessage::Delete)));
        }
        let selected = viewer.selected_annotation();
        if matches!(key.as_ref(), Key::Named(Named::Enter))
            && viewer.edit.text.is_none()
            && selected.is_some_and(|(_, annotation)| marks::takes_note(annotation))
        {
            return Some(self.update(Message::Edit(EditMessage::OpenNote)));
        }
        if self.read_only && deletes {
            return None;
        }
        if deletes && self.pages_focus && self.sidebar == Some(Sidebar::Thumbnails) {
            return Some(self.page_action(PageAction::Delete));
        }
        if self.image_mode {
            return None;
        }
        let paged = self.slideshow.is_some() || viewer.mode != ViewMode::Continuous;
        let page_height = viewer.view.height * 0.9;
        let message = match key.as_ref() {
            Key::Named(Named::ArrowDown) if paged && self.slideshow.is_some() => {
                PdfMessage::NextPage
            }
            Key::Named(Named::ArrowUp) if paged && self.slideshow.is_some() => {
                PdfMessage::PreviousPage
            }
            Key::Named(Named::ArrowRight) if paged => PdfMessage::NextPage,
            Key::Named(Named::ArrowLeft) if paged => PdfMessage::PreviousPage,
            Key::Named(Named::PageDown) if paged => PdfMessage::NextPage,
            Key::Named(Named::PageUp) if paged => PdfMessage::PreviousPage,
            Key::Named(Named::Space) if paged && !modifiers.shift() => PdfMessage::NextPage,
            Key::Named(Named::Space) if paged => PdfMessage::PreviousPage,
            Key::Named(Named::ArrowDown) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: LINE_SCROLL,
            },
            Key::Named(Named::ArrowUp) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: -LINE_SCROLL,
            },
            Key::Named(Named::ArrowRight) => PdfMessage::ScrollBy {
                dx: LINE_SCROLL,
                dy: 0.0,
            },
            Key::Named(Named::ArrowLeft) => PdfMessage::ScrollBy {
                dx: -LINE_SCROLL,
                dy: 0.0,
            },
            Key::Named(Named::PageDown) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: page_height,
            },
            Key::Named(Named::PageUp) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: -page_height,
            },
            Key::Named(Named::Space) if modifiers.shift() => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: -page_height,
            },
            Key::Named(Named::Space) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: page_height,
            },
            _ => return None,
        };
        Some(self.viewer_update(message))
    }

    pub fn view(&self) -> Element<'_, Message> {
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let body: Element<'_, Message> = match &self.state {
            State::Opening(_) => {
                component::empty_state(Icon::Draft, crate::fl!("pdf-opening"), name)
            }
            State::Failed(error) => {
                component::empty_state(Icon::Error, crate::fl!("pdf-open-failed"), error.as_str())
            }
            State::Locked {
                password, wrong, ..
            } => self.password_view(name, password, *wrong),
            State::Ready(viewer) if self.slideshow.is_some() => {
                self.canvas(viewer, Some(Color::BLACK))
            }
            State::Ready(viewer) => {
                // Hidden parts leave an empty slot, so the canvas keeps its
                // place in the widget tree, and with it the scroll position.
                let (sidebar, handle): (Element<'_, Message>, Element<'_, Message>) =
                    match self.sidebar {
                        Some(sidebar) => (
                            container(self.sidebar_view(viewer, sidebar))
                                .clip(true)
                                .width(self.sidebar_width.value)
                                .height(Fill)
                                .style(style::side)
                                .into(),
                            resize::handle(Message::SidebarResized).into(),
                        ),
                        None => (space().into(), space().into()),
                    };
                let markup = self.markup_bar.then(|| self.markup_toolbar(viewer));
                let (top, bottom) = component::bar_insets(self.markup_bar);
                // The panels keep their sides in every language.
                let content = iced::widget::row![
                    component::between_bars(sidebar, top, bottom),
                    component::between_bars(handle, top, bottom),
                    self.canvas(viewer, None)
                ];
                let bars = component::window_bars(
                    self.toolbar(viewer),
                    markup,
                    content.into(),
                    self.bars_shown(),
                );
                // The panels on the right run the window's whole height,
                // and the bars end where they begin. Last, so opening one
                // leaves the canvas where it is in the widget tree.
                let mut window = iced::widget::row![bars].height(Fill);
                if let Some(metadata) = &self.inspector {
                    window = window.push(self.inspector_view(viewer, metadata.as_ref()));
                }
                window.into()
            }
        };
        let body = container(body)
            .width(Fill)
            .height(Fill)
            .style(style::ground);
        // Stacks take their size from the first layer.
        let full = || Element::from(space().width(Fill).height(Fill));
        // Layers over the document are always in the tree, empty when not
        // shown, so opening one keeps the scroll position underneath.
        let notice: Element<'_, Message> = match &self.notice {
            Some(notice) => component::snackbar_above_bar(
                full(),
                notice,
                Message::DismissNotice,
                self.markup_bar,
            ),
            None => space().into(),
        };
        let dialog: Element<'_, Message> = if let Some(reason) = &self.review_issue {
            let mut choices = vec![
                ui::button(Kind::Outlined, crate::fl!("common-cancel"))
                    .on_press(Message::DismissReview(false))
                    .into(),
            ];
            if self.waiting_to_close.is_some() {
                choices.push(
                    ui::button(Kind::Outlined, crate::fl!("image-close-anyway"))
                        .on_press(Message::DismissReview(true))
                        .into(),
                );
            }
            choices.push(
                ui::button(Kind::Filled, crate::fl!("markup-retry"))
                    .on_press(Message::RetryReview)
                    .into(),
            );
            component::dialog(
                full(),
                Some(Icon::ChatBubble),
                crate::fl!("markup-comments-local"),
                format!("{}\n\n{reason}", crate::fl!("markup-review-unsaved")),
                choices,
            )
        } else if let Some(conflict) = self.conflict {
            self.conflict_dialog(full(), conflict)
        } else if let Some(reason) = &self.failed_close {
            let reason = match &self.copy_error {
                Some(error) => format!("{reason}\n\n{error}"),
                None => reason.clone(),
            };
            let choice = |kind, label, message| {
                ui::button(kind, label)
                    .on_press_maybe((!self.copying && self.saving == 0).then_some(message))
            };
            let choices = column![
                row![
                    choice(
                        Kind::Outlined,
                        crate::fl!("image-close-anyway"),
                        Message::DiscardChanges(true),
                    ),
                    choice(
                        Kind::Outlined,
                        crate::fl!("common-cancel"),
                        Message::DiscardChanges(false),
                    ),
                ]
                .spacing(8),
                row![
                    choice(
                        Kind::Outlined,
                        crate::fl!("pdf-save-copy"),
                        Message::SaveCopy
                    ),
                    choice(Kind::Filled, crate::fl!("markup-retry"), Message::RetrySave),
                ]
                .spacing(8),
            ]
            .spacing(8)
            .align_x(ui::dir::end());
            component::dialog(
                full(),
                Some(Icon::EditDocument),
                crate::fl!("pdf-conflict-title"),
                reason,
                vec![choices.into()],
            )
        } else if self.signature_dialog.is_some() {
            self.signature_dialog_view(full())
        } else if self.redact_confirm {
            self.redact_dialog(full())
        } else if self.export_dialog.is_some() {
            self.export_dialog_view(full())
        } else if self.dropped_pdfs.is_some() {
            self.dropped_pdfs_dialog(full())
        } else {
            space().into()
        };
        iced::widget::stack![body, notice, dialog].into()
    }

    fn conflict_dialog<'a>(
        &'a self,
        base: Element<'a, Message>,
        conflict: Conflict,
    ) -> Element<'a, Message> {
        let mut reason = match conflict {
            Conflict::Changed => crate::fl!("pdf-conflict-changed"),
            Conflict::Missing => crate::fl!("pdf-conflict-missing"),
            Conflict::Unreadable => crate::fl!("pdf-conflict-unreadable"),
        };
        if let Some(error) = &self.copy_error {
            reason = format!("{reason}\n\n{error}");
        }
        let choice = |kind, label, message| {
            ui::button(kind, label)
                .on_press_maybe((!self.copying).then_some(message))
                .into()
        };
        let mut choices = vec![choice(
            Kind::Outlined,
            crate::fl!("common-cancel"),
            Message::DiscardChanges(false),
        )];
        if self.waiting_to_close.is_some() {
            choices.push(choice(
                Kind::Outlined,
                crate::fl!("image-close-anyway"),
                Message::DiscardChanges(true),
            ));
        }
        choices.push(choice(
            Kind::Filled,
            crate::fl!("pdf-save-copy"),
            Message::SaveCopy,
        ));
        component::dialog(
            base,
            Some(Icon::EditDocument),
            crate::fl!("pdf-conflict-title"),
            reason,
            choices,
        )
    }

    fn password_view<'a>(
        &'a self,
        name: String,
        password: &'a str,
        wrong: bool,
    ) -> Element<'a, Message> {
        let mut content = column![
            icon::icon(Icon::Lock, 48).style(style::on_surface_variant),
            ui::styled(
                crate::fl!("pdf-password-protected", name = name),
                Type::TitleLarge
            ),
            container(component::text_field(
                crate::i18n::lasting(crate::fl!("pdf-password")),
                password,
                |input| input
                    .secure(true)
                    .on_input(Message::PasswordChanged)
                    .on_submit(Message::SubmitPassword),
            ))
            .width(320),
        ]
        .spacing(16)
        .align_x(Center);
        if wrong {
            content = content.push(ui::aligned(
                ui::styled(crate::fl!("pdf-password-wrong"), Type::BodyMedium)
                    .style(style::error_text),
            ));
        }
        content = content.push(
            ui::button(Kind::Filled, crate::fl!("pdf-unlock")).on_press(Message::SubmitPassword),
        );
        container(content).center(Fill).into()
    }

    fn canvas<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        backdrop: Option<Color>,
    ) -> Element<'a, Message> {
        let (top, bottom) = if backdrop.is_some() {
            (0.0, 0.0)
        } else {
            component::bar_insets(self.markup_bar)
        };
        let padding = iced::Padding {
            top,
            bottom,
            ..iced::Padding::ZERO
        };
        let mut canvas = PageCanvas::new(viewer, (top, bottom), Message::Viewer);
        if let Some(color) = backdrop {
            canvas = canvas.backdrop(color);
        }
        let scrollbar = if backdrop.is_some() {
            Scrollbar::hidden()
        } else {
            component::thin_scrollbar()
        };
        // Padding scrolls with the pages. The first and last page can rest
        // clear of the controls and the scrollable still paints edge to edge.
        let scroll = scrollable(container(canvas).padding(padding))
            .id(self.canvas_id.clone())
            .direction(Direction::Both {
                vertical: scrollbar,
                horizontal: scrollbar,
            })
            .style(style::scrollbar)
            .width(Fill)
            .height(Fill);
        if backdrop.is_some() {
            return scroll.into();
        }
        // Pin editors and the drop target to the same logical origin used
        // by the viewer, even when no editor is active.
        let editors = self
            .page_editors(viewer)
            .unwrap_or_else(|| space().width(Fill).height(Fill).into());
        let editors = container(ui::probe::probe(editors, &self.canvas_bounds)).padding(padding);
        iced::widget::stack![scroll, editors].into()
    }

    /// The toolbar, with groups that do not fit the window's width in a
    /// "More" menu at its end.
    fn toolbar<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        component::toolbar(iced::widget::responsive(move |size| {
            component::with_toolbar_tips(self.markup_bar, || self.toolbar_at(viewer, size.width))
        }))
    }

    fn toolbar_at<'a>(&'a self, viewer: &'a PdfViewer, width: f32) -> Element<'a, Message> {
        let _fixed = ui::dir::fixed();
        use ui::toolbar::{Priority, Tool, Toolbar};
        let sidebar_toggle = Tool::new(
            if self.sidebar.is_some() {
                Icon::LeftPanelClose
            } else {
                Icon::LeftPanelOpen
            },
            crate::fl!("pdf-sidebar"),
            Some(Message::ShowSidebar(match self.sidebar {
                Some(_) => None,
                None => Some(Sidebar::Thumbnails),
            })),
        )
        .selected(self.sidebar.is_some());
        let page_label = viewer.page_label(viewer.current);
        // As wide as the longest page number, so that the bar stays still as
        // pages change.
        let digits = viewer.longest_label().min(PAGE_DIGITS);
        let page_width = ui::font::measure(&"0".repeat(digits), Type::BodyMedium).ceil() + 10.0;
        let page_box = text_input("", self.page_input.as_deref().unwrap_or(&page_label))
            .id(self.page_input_id.clone())
            .on_input(Message::PageInputChanged)
            .on_submit(Message::PageInputSubmitted)
            .style(|theme, status| {
                let mut field = style::bare_field(theme, status);
                let focused = matches!(status, text_input::Status::Focused { .. });
                let hovered = matches!(status, text_input::Status::Hovered);
                if focused || hovered {
                    field.background = ui::Scheme::of(theme).hover.into();
                    field.border = style::field_border(&ui::Scheme::of(theme), focused);
                }
                field
            })
            .align_x(iced::Right)
            .size(14)
            .padding([5, 4])
            .width(page_width);
        // A plus says that pages are still being laid out.
        let pages_label = if viewer.growing {
            crate::fl!("pdf-page-of", count = format!("{}+", viewer.page_count()))
        } else {
            crate::fl!("pdf-page-of", count = viewer.page_count())
        };
        let pages_width = ui::font::measure(&pages_label, Type::BodyMedium).ceil();
        let pages = ui::styled(pages_label, Type::BodyMedium).style(style::on_surface_variant);
        let fit = |glyph: Icon, label: String, selected: bool, zoom: Zoom| {
            Tool::new(glyph, label, Some(Message::Viewer(PdfMessage::Zoom(zoom))))
                .selected(selected)
        };
        let modes = MODES.iter().map(|mode| {
            Tool::new(
                mode.icon(),
                mode.label(),
                Some(Message::ModeSelected(*mode)),
            )
            .selected(viewer.mode == mode.0)
        });

        let search = &viewer.search;
        let matches = if search.query.trim().is_empty() {
            String::new()
        } else if search.matches.is_empty() && search.finished {
            crate::fl!("pdf-search-not-found")
        } else if search.matches.is_empty() {
            crate::fl!("pdf-searching")
        } else {
            let current = search.current.map_or(0, |current| current + 1);
            let total = search.matches.len();
            if search.finished {
                crate::fl!("pdf-search-match", current = current, total = total)
            } else {
                crate::fl!("pdf-search-match-more", current = current, total = total)
            }
        };
        let has_matches = !search.matches.is_empty();
        let mut bar = Toolbar::new(
            width,
            self.fullscreen,
            Message::ToggleFullscreen,
            Message::CloseWindow,
        );
        bar.group(
            [ui::toolbar::open_file(Message::Open), sidebar_toggle],
            Priority::Open,
        );
        // Keep the page number and count in the interface's reading direction.
        bar.push(
            {
                let _reading = ui::dir::reading();
                container(row![page_box, pages].spacing(4).align_y(Center))
                    .padding(iced::Padding::ZERO.left(2).right(6))
                    .height(component::TOOL_WIDTH)
                    .align_y(Center)
                    .into()
            },
            page_width + pages_width + 4.0 + 8.0,
            Priority::Page,
        );
        bar.view();
        let zoom = |level| Message::Viewer(PdfMessage::Zoom(level));
        bar.zoom(
            (crate::fl!("pdf-zoom-out"), Some(zoom(Zoom::Out))),
            crate::fl!(
                "pdf-zoom-percent",
                percent = ((viewer.layout.zoom * 100.0).round() as i64)
            ),
            (crate::fl!("pdf-actual-size"), zoom(Zoom::ActualSize)),
            (crate::fl!("pdf-zoom-in"), Some(zoom(Zoom::In))),
        );
        bar.group(
            [
                fit(
                    Icon::FitPage,
                    crate::fl!("pdf-fit-page"),
                    viewer.fit == Fit::Page,
                    Zoom::FitPage,
                ),
                fit(
                    Icon::FitWidth,
                    crate::fl!("pdf-fit-width"),
                    viewer.fit == Fit::Width,
                    Zoom::FitWidth,
                ),
            ],
            Priority::Fit,
        );
        bar.divided();
        bar.in_more(modes);
        bar.actions();
        if !self.read_only {
            bar.in_more([
                Tool::new(
                    Icon::RotateLeft,
                    crate::fl!("pdf-rotate-left"),
                    Some(Message::PageAction(PageAction::RotateLeft)),
                ),
                Tool::new(
                    Icon::RotateRight,
                    crate::fl!("pdf-rotate-right"),
                    Some(Message::PageAction(PageAction::RotateRight)),
                ),
            ]);
        }
        bar.menu(
            self.pages_menu(viewer, false),
            self.pages_menu(viewer, true),
            Priority::Rotate,
        );
        bar.search(
            text_input(
                crate::i18n::lasting(crate::fl!("pdf-search")),
                &search.query,
            )
            .align_x(crate::ui::dir::input_align(&search.query))
            .id(self.search_id.clone())
            .on_input(|query| Message::Viewer(PdfMessage::SearchChanged(query)))
            .on_submit(Message::Viewer(PdfMessage::NextMatch)),
            matches,
            has_matches.then_some((
                Message::Viewer(PdfMessage::PreviousMatch),
                Message::Viewer(PdfMessage::NextMatch),
            )),
            &self.search_in_more,
        );
        if !self.read_only {
            let history = &viewer.edit.history;
            bar.history(
                self.markup_bar,
                (
                    crate::fl!("pdf-undo"),
                    (viewer.edit.can_undo() && !viewer.edit.has_draft())
                        .then(|| Message::Edit(EditMessage::Undo)),
                ),
                (
                    crate::fl!("pdf-redo"),
                    (history.can_redo() && !viewer.edit.has_draft())
                        .then(|| Message::Edit(EditMessage::Redo)),
                ),
            );
            // Offer Copy from the reading toolbar without scanning the
            // document for annotations each time the window opens.
            if !self.markup_bar {
                let local = !viewer.edit.comments.pages.is_empty();
                let label = if local {
                    crate::fl!("markup-copy-combined")
                } else {
                    crate::fl!("markup-copy-marks")
                };
                let copy = Tool::new(Icon::ContentCopy, label, Some(Message::CopyMarks));
                if local
                    || viewer
                        .markup
                        .get(&viewer.current)
                        .is_some_and(|page| page.annotations.iter().any(marks::is_mark))
                {
                    bar.tool(copy, Priority::Edit);
                } else {
                    bar.in_more([copy]);
                }
            }
            let comment = super::markup::Tool::Comment;
            let active = viewer.edit.tool == comment;
            let choose = if active {
                super::markup::Tool::Select
            } else {
                comment
            };
            bar.edit_tool(
                Tool::new(
                    Icon::ChatBubble,
                    crate::fl!("markup-tool-note"),
                    Some(Message::Edit(EditMessage::SetTool(choose))),
                )
                .selected(active),
            );
            bar.edit(
                crate::fl!("pdf-markup"),
                self.markup_bar,
                Some(Message::ToggleMarkupBar),
            );
        }
        if self.has_source {
            bar.edit(
                crate::fl!("markdown-edit-source"),
                false,
                Some(Message::ShowSource),
            );
        }
        bar.push(
            ui::export::menu(
                crate::fl!("pdf-export"),
                Some(Message::PageAction(PageAction::Export)),
                Some(Message::Print),
                self.menu == Some(Menu::Export),
                |open| Message::Menu(open.then_some(Menu::Export)),
            ),
            component::TOOL_WIDTH,
            Priority::Export,
        );
        bar.tool(
            Tool::new(
                Icon::Info,
                crate::fl!("pdf-inspector"),
                Some(Message::ToggleInspector),
            )
            .selected(self.inspector.is_some()),
            Priority::Inspect,
        );
        bar.options(
            Message::ToggleFloatingBars,
            (crate::fl!("pdf-settings"), Message::OpenSettings),
        );
        let open = self.overflow == Some(Bar::Main);
        bar.finish(
            open,
            Message::Overflow((!open).then_some(Bar::Main)),
            Message::Overflow(None),
        )
    }

    fn toggle_inspector(&mut self) -> Task<Message> {
        if self.inspector.take().is_some() {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        self.inspector = Some(None);
        Task::perform(viewer.handle.metadata(), |result| {
            Message::MetadataLoaded(result.unwrap_or_default())
        })
    }

    /// Everything about the document: the file, its information entries,
    /// and its pages.
    fn inspector_view<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        metadata: Option<&'a apochromatic_pdf::engine::Metadata>,
    ) -> Element<'a, Message> {
        use crate::info::{self, Fact};
        let fact = |label: String, value: String| -> Fact { (label, value) };
        let mut document = Vec::new();
        if let Some(metadata) = metadata {
            document.extend([
                fact(crate::fl!("pdf-inspector-title"), metadata.title.clone()),
                fact(crate::fl!("pdf-inspector-author"), metadata.author.clone()),
                fact(
                    crate::fl!("pdf-inspector-subject"),
                    metadata.subject.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-keywords"),
                    metadata.keywords.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-created"),
                    info::pdf_date(&metadata.created),
                ),
                fact(
                    crate::fl!("pdf-inspector-modified"),
                    info::pdf_date(&metadata.modified),
                ),
                fact(
                    crate::fl!("pdf-inspector-application"),
                    metadata.creator.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-producer"),
                    metadata.producer.clone(),
                ),
                fact(crate::fl!("pdf-inspector-version"), metadata.format.clone()),
                fact(
                    crate::fl!("pdf-inspector-security"),
                    match metadata.encryption.as_str() {
                        "" | "None" => crate::fl!("pdf-inspector-not-encrypted"),
                        other => crate::fl!("pdf-inspector-encrypted", method = other),
                    },
                ),
            ]);
        }
        let count = viewer.page_count();
        let page_count = crate::fl!("pdf-inspector-page-count", count = count);
        let mut dimensions = Vec::new();
        if let Some(size) = viewer.info.page_sizes.get(viewer.current) {
            let millimetres = |points: f32| points / 72.0 * 25.4;
            dimensions.push(fact(
                crate::fl!("pdf-inspector-page-size"),
                crate::fl!(
                    "pdf-inspector-page-size-value",
                    width_mm = format!("{:.0}", millimetres(size.width)),
                    height_mm = format!("{:.0}", millimetres(size.height)),
                    width_in = format!("{:.2}", size.width / 72.0),
                    height_in = format!("{:.2}", size.height / 72.0)
                ),
            ));
        }
        let width = self.inspector_width.value;
        let details: Element<'a, Message> = if metadata.is_none() {
            ui::styled(crate::fl!("pdf-loading"), Type::BodyMedium)
                .style(style::on_surface_variant)
                .into()
        } else {
            info::section(crate::fl!("pdf-inspector-document"), document, width)
        };
        let content = crate::column![
            info::file_view(
                &self.path,
                crate::fl!("pdf-inspector-file"),
                width,
                Some(page_count),
                dimensions
            ),
            details,
        ]
        .spacing(8);
        info::inspector(
            crate::fl!("pdf-inspector"),
            Message::ToggleInspector,
            content.into(),
            width,
            Message::InspectorResized,
        )
    }

    fn sidebar_view<'a>(&'a self, viewer: &'a PdfViewer, sidebar: Sidebar) -> Element<'a, Message> {
        let tab = |label: &'a str, glyph: Icon, which: Sidebar| component::Tab {
            label,
            icon: Some(glyph),
            selected: sidebar == which,
            on_press: Message::ShowSidebar(Some(which)),
        };
        let mut tabs = vec![
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-pages")),
                Icon::GridView,
                Sidebar::Thumbnails,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-contents")),
                Icon::Toc,
                Sidebar::Contents,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-bookmarks")),
                Icon::Bookmarks,
                Sidebar::Bookmarks,
            ),
        ];
        // A deck has no notes to list.
        if !self.read_only {
            tabs.insert(
                2,
                tab(
                    crate::i18n::lasting(crate::fl!("pdf-tab-notes")),
                    Icon::StickyNote,
                    Sidebar::Notes,
                ),
            );
        }
        let tabs = component::tabs(tabs);
        let list: Element<'a, Message> = match sidebar {
            Sidebar::Thumbnails => {
                let gap = self.dragging_gap();
                let count = viewer.page_count();
                let thumbnails = viewer
                    .info
                    .page_sizes
                    .iter()
                    .enumerate()
                    .map(|(page, size)| {
                        let dragged = self.is_dragged(page);
                        thumbnail(
                            viewer,
                            page,
                            *size,
                            self.thumbnail_width(),
                            gap == Some(page),
                            dragged,
                        )
                    });
                let list = column(thumbnails)
                    .push(pages_ui::drop_marker(gap == Some(count)))
                    .spacing(0)
                    .width(Fill)
                    .align_x(Center);
                let list = mouse_area(container(list).padding([0, 16]))
                    .on_move(Message::ThumbnailsMoved)
                    .on_exit(Message::ThumbnailsLeft);
                ui::probe::probe(
                    component::scroll(list)
                        .on_scroll(Message::ThumbnailsScrolled)
                        .id(self.thumbnails_id.clone())
                        .height(Fill),
                    &self.thumbnails_bounds,
                )
            }
            // Nothing yet, as a word would only flash by.
            Sidebar::Contents if self.outline_waits => space().into(),
            Sidebar::Contents if !self.outline_loaded => {
                component::empty_state(Icon::Toc, crate::fl!("pdf-loading"), "")
            }
            Sidebar::Contents if viewer.info.outline.is_empty() => component::empty_state(
                Icon::Toc,
                crate::fl!("pdf-no-outline"),
                crate::fl!("pdf-no-outline-detail"),
            ),
            Sidebar::Notes => self.notes_view(viewer),
            Sidebar::Bookmarks if self.bookmarks.is_empty() => component::empty_state(
                Icon::Bookmarks,
                crate::fl!("pdf-no-bookmarks"),
                match crate::shortcuts::label(Action::ToggleBookmark) {
                    Some(keys) => crate::fl!("pdf-no-bookmarks-detail", keys = keys),
                    None => crate::fl!("pdf-no-bookmarks-detail-unbound"),
                },
            ),
            Sidebar::Bookmarks => component::scroll(
                column(self.bookmarks.iter().map(|bookmark| {
                    let label = format!("{}  {}", viewer.page_label(bookmark.page), bookmark.title);
                    row![
                        component::content_list_row(
                            Some(Icon::Bookmark),
                            label,
                            0.0,
                            bookmark.page == viewer.current,
                            Some(Message::Viewer(PdfMessage::GoTo {
                                page: bookmark.page,
                                point: None
                            })),
                        ),
                        component::tip(
                            ui::icon_button(Icon::Close)
                                .on_press(Message::ToggleBookmark(bookmark.page)),
                            crate::fl!("pdf-remove-bookmark")
                        ),
                    ]
                    .spacing(4)
                    .align_y(Center)
                    .into()
                }))
                .spacing(2)
                .padding(12)
                .width(Fill),
            )
            .height(Fill)
            .into(),
            Sidebar::Contents => {
                let mut entries = Vec::new();
                outline_entries(&viewer.info.outline, 0, viewer.current, &mut entries);
                component::scroll(column(entries).spacing(2).padding(12).width(Fill))
                    .height(Fill)
                    .into()
            }
        };
        column![tabs, list].into()
    }
}

/// How `key`, pressed with Shift, moves the end of the text selection: by
/// words with Ctrl (Option on macOS), and to the ends of the line or the
/// document with Home and End or, on macOS, with Command and an arrow.
fn extends(key: &Key, modifiers: Modifiers) -> Option<Extend> {
    let Key::Named(named) = key else {
        return None;
    };
    let words = modifiers.jump();
    let edges = modifiers.macos_command();
    let whole = modifiers.command();
    if modifiers.logo() && !edges || modifiers.alt() && !words {
        return None;
    }
    let step = match named {
        Named::ArrowLeft | Named::ArrowRight => {
            let forward = *named == Named::ArrowRight;
            if edges {
                Move::LineEnd { forward }
            } else if words {
                Move::Word { forward }
            } else {
                Move::Letter { forward }
            }
        }
        Named::ArrowUp | Named::ArrowDown => {
            let down = *named == Named::ArrowDown;
            if edges {
                return Some(Extend::Document { end: down });
            }
            Move::Line { down }
        }
        Named::Home | Named::End => {
            let forward = *named == Named::End;
            if whole {
                return Some(Extend::Document { end: forward });
            }
            Move::LineEnd { forward }
        }
        _ => return None,
    };
    Some(Extend::By(step))
}

fn thumbnail_height(size: &apochromatic_pdf::geometry::Size, width: f32) -> f32 {
    width * size.height / size.width.max(1.0)
}

fn thumbnail<'a>(
    viewer: &'a PdfViewer,
    page: usize,
    size: apochromatic_pdf::geometry::Size,
    width: f32,
    marker: bool,
    dragged: bool,
) -> Element<'a, Message> {
    let height = thumbnail_height(&size, width);
    let picture: Element<'a, Message> = match viewer.previews.get(&page) {
        Some(handle) => image(handle.clone())
            .width(width)
            .height(height)
            .border_radius(style::THUMBNAIL_RADIUS)
            .opacity(if dragged { 0.4_f32 } else { 1.0 })
            .into(),
        None => container(space::horizontal())
            .width(width)
            .height(height)
            .style(|_| container::Style {
                background: Some(Color::WHITE.into()),
                border: iced::border::rounded(style::THUMBNAIL_RADIUS),
                ..container::Style::default()
            })
            .into(),
    };
    let current = page == viewer.current;
    let selected = if viewer.selected_pages.is_empty() {
        current
    } else {
        viewer.selected_pages.contains(&page)
    };
    let framed = container(picture)
        .padding(style::THUMBNAIL_RING)
        .style(move |theme: &iced::Theme| style::thumbnail(theme, selected));
    let label = ui::styled(viewer.page_label(page), Type::LabelMedium);
    let label = if current {
        label
    } else {
        label.style(style::on_surface_variant)
    };
    column![
        pages_ui::drop_marker(marker),
        mouse_area(column![framed, label].align_x(Center).spacing(4))
            .on_press(Message::ThumbnailPressed(page))
            .interaction(iced::mouse::Interaction::Idle),
    ]
    .align_x(Center)
    .spacing(4)
    .height(Length::Fixed(height + THUMBNAIL_SPACING))
    .into()
}

/// The most characters the page number has room for; longer labels scroll.
const PAGE_DIGITS: usize = 8;

fn outline_entries<'a>(
    items: &'a [OutlineItem],
    depth: usize,
    current: usize,
    entries: &mut Vec<Element<'a, Message>>,
) {
    for item in items {
        let target = match &item.target {
            Some(LinkTarget::Page { index, point }) => Some((*index, *point)),
            Some(LinkTarget::Uri(_)) | None => None,
        };
        let selected = target.is_some_and(|(index, _)| index == current);
        let message = target.map(|(page, point)| Message::Viewer(PdfMessage::GoTo { page, point }));
        entries.push(
            component::outline_row(item.title.as_str(), depth as f32 * 12.0, selected, message)
                // Closer than other lists, as the contents run long.
                .into(),
        );
        outline_entries(&item.children, depth + 1, current, entries);
    }
}

/// The title of the last outline entry starting at or before `page`, or the
/// page label.
fn bookmark_title(viewer: &PdfViewer, page: usize) -> String {
    fn walk<'a>(items: &'a [OutlineItem], page: usize, best: &mut Option<(usize, &'a str)>) {
        for item in items {
            if let Some(LinkTarget::Page { index, .. }) = item.target
                && index <= page
                && best.is_none_or(|(best_index, _)| index >= best_index)
            {
                *best = Some((index, &item.title));
            }
            walk(&item.children, page, best);
        }
    }
    let mut best = None;
    walk(&viewer.info.outline, page, &mut best);
    best.map_or_else(
        || crate::fl!("pdf-bookmark-page", page = viewer.page_label(page)),
        |(_, title)| title.to_owned(),
    )
}

/// A page label or 1-based page number to a page index.
fn resolve_page(input: &str, viewer: &PdfViewer) -> Option<usize> {
    let input = input.trim();
    if let Some(page) = viewer
        .info
        .page_labels
        .iter()
        .position(|label| label.as_deref() == Some(input))
    {
        return Some(page);
    }
    let number: usize = input.parse().ok()?;
    // A page not laid out yet is shown once it is.
    let known = number <= viewer.page_count() || viewer.growing;
    number.checked_sub(1).filter(|_| known)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::markup::Tool;
    use crate::pdf::viewer::selection::tests::{PROSE, reader};

    fn deck_window() -> PdfWindow {
        let (mut window, _opening) = PdfWindow::open(PathBuf::from("missing.pptx"));
        window.read_only = true;
        window
    }

    #[test]
    fn deferred_titles_look_and_act_like_regular_contents_rows() {
        use iced::advanced::renderer::{Headless, Style};
        use iced::mouse::{self, Cursor};
        use iced::{Event, Point, Size, window};
        use iced_runtime::{UserInterface, user_interface::Cache};

        let theme = ui::scheme::theme("contents".into(), ui::scheme::DEFAULT_SEED, false);
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            14.into(),
            Some("tiny-skia"),
        ))
        .expect("software renderer");
        let size = Size::new(216.0, 48.0);
        let cursor = Cursor::Available(Point::new(80.0, 12.0));
        let events = [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            Event::Window(window::Event::RedrawRequested(iced::time::Instant::now())),
        ];
        let mut render = |row: Element<'_, usize>| {
            let mut view = UserInterface::build(row, size, Cache::default(), &mut renderer);
            let mut messages = Vec::new();
            let _ = view.update(
                &events,
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            assert_eq!(messages, [17]);
            view.draw(
                &mut renderer,
                &theme,
                &Style {
                    text_color: Color::BLACK,
                },
                cursor,
            );
            renderer.screenshot(Size::new(270, 60), 1.25, Color::WHITE)
        };
        for (label, inset, selected) in [
            ("Introduction", 0.0, false),
            (
                "Chapitre 5 – Une entrée qui dépasse la largeur du volet",
                24.0,
                true,
            ),
            ("مقدمة للفصل التالي", 12.0, false),
        ] {
            let old = component::content_list_row(None, label, inset, selected, Some(17));
            let new = component::outline_row(label, inset, selected, Some(17));
            let expected = render(old.into());
            assert!(!expected.is_empty());
            assert!(
                render(new.into()) == expected,
                "contents row differs for {label}"
            );
        }
    }

    #[test]
    fn keys_with_shift_extend_the_selection() {
        let key = |named, modifiers| extends(&Key::Named(named), modifiers | Modifiers::SHIFT);
        let none = Modifiers::empty();
        assert_eq!(
            key(Named::ArrowRight, none),
            Some(Extend::By(Move::Letter { forward: true }))
        );
        assert_eq!(
            key(Named::ArrowUp, none),
            Some(Extend::By(Move::Line { down: false }))
        );
        assert_eq!(
            key(Named::End, none),
            Some(Extend::By(Move::LineEnd { forward: true }))
        );
        assert_eq!(
            key(Named::Home, Modifiers::COMMAND),
            Some(Extend::Document { end: false })
        );
        let words = if cfg!(target_os = "macos") {
            Modifiers::ALT
        } else {
            Modifiers::CTRL
        };
        assert_eq!(
            key(Named::ArrowLeft, words),
            Some(Extend::By(Move::Word { forward: false }))
        );
        assert_eq!(key(Named::Space, none), None);
        assert_eq!(key(Named::PageDown, none), None);
    }

    #[test]
    fn a_read_only_window_never_saves() {
        let mut window = deck_window();
        window.save_generation = 3;
        assert!(!window.may_write());
        assert!(window.flush().is_none());
        let mut editable = PdfWindow::open(PathBuf::from("missing.pdf")).0;
        editable.save_generation = 3;
        assert!(editable.flush().is_some());
    }

    #[test]
    fn a_read_only_window_ignores_edits_and_keeps_copying() {
        use super::super::viewer::editing::EditMessage;
        for action in [
            PageAction::RotateLeft,
            PageAction::RotateRight,
            PageAction::Delete,
            PageAction::InsertBlank,
            PageAction::InsertFile,
            PageAction::Paste,
            PageAction::Crop,
            PageAction::Redact,
        ] {
            assert!(edits(&Message::PageAction(action)), "{action:?}");
        }
        for action in [PageAction::Copy, PageAction::SelectAll, PageAction::Export] {
            assert!(!edits(&Message::PageAction(action)), "{action:?}");
        }
        assert!(edits(&Message::ToggleMarkupBar));
        assert!(edits(&Message::Edit(EditMessage::Undo)));
        assert!(edits(&Message::InsertRead(Ok(Vec::new()))));
        assert!(!edits(&Message::Print));

        let mut window = deck_window();
        for action in [
            Action::RotateLeft,
            Action::RotateRight,
            Action::Crop,
            Action::Paste,
            Action::ShowMarkup,
            Action::Comment,
            Action::Undo,
            Action::Redo,
        ] {
            assert!(window.shortcut(action).is_none(), "{action:?}");
        }
        assert!(window.insert_files(vec![PathBuf::from("a.pdf")]).units() == 0);
    }

    /// A window for pages of text, with the text of page 1 not there yet.
    fn text_window() -> PdfWindow {
        let mut window = PdfWindow::open(PathBuf::from("missing.pdf")).0;
        let mut viewer = reader(&[PROSE, PROSE, PROSE]);
        viewer.texts.remove(&1);
        window.state = State::Ready(Box::new(viewer));
        window
    }

    fn choose_comment(window: &mut PdfWindow) {
        let State::Ready(viewer) = &mut window.state else {
            unreachable!()
        };
        viewer.edit.area = Some((
            0,
            apochromatic_pdf::geometry::Rect::new(50., 50., 240., 96.),
        ));
        let _ = window.update(Message::Edit(EditMessage::SetTool(Tool::Comment)));
    }

    #[test]
    fn leaving_comment_mode_retires_its_hint_and_keeps_other_notices() {
        let mut window = text_window();
        let _ = window.shortcut(Action::Comment);
        assert_eq!(window.notice, Some(crate::fl!("markup-comments-help")));
        let _ = window.shortcut(Action::Escape);
        assert!(window.notice.is_none());
        let _ = window.shortcut(Action::Comment);
        window.notice = Some("Save failed".to_owned());
        let _ = window.update(Message::Edit(EditMessage::SetTool(Tool::Select)));
        assert_eq!(window.notice.as_deref(), Some("Save failed"));
    }

    #[test]
    fn storage_choice_cannot_paste_into_the_pdf_and_escape_leaves_it_untouched() {
        let mut window = text_window();
        choose_comment(&mut window);
        assert_eq!(window.shortcut(Action::Paste).unwrap().units(), 0);
        for late in [
            Message::Pasted(Ok(crate::paste::Clip::Text("unexpected".into()))),
            Message::PastedText(Some("unexpected".into())),
            Message::Edit(EditMessage::PasteText("unexpected".into(), None)),
        ] {
            let _ = window.update(late);
        }
        let State::Ready(viewer) = &window.state else {
            unreachable!()
        };
        assert!(viewer.edit.text.as_ref().unwrap().is_new_comment());
        assert!(!viewer.edit.history.can_undo());
        let _ = window.shortcut(Action::Escape);
        assert!(window.before_close(false).is_none());
        assert_eq!(window.edits(), 0);
    }

    #[test]
    fn a_dirty_comment_survives_undo_page_changes_and_a_close_request() {
        use crate::pdf::viewer::editing::Destination;
        use iced::widget::text_editor::{Action as Input, Edit};
        let mut window = text_window();
        choose_comment(&mut window);
        let _ = window.update(Message::Edit(EditMessage::ChooseDestination(Some(
            Destination::Pdf,
        ))));
        let _ = window.update(Message::Edit(EditMessage::TextAction(Input::Edit(
            Edit::Paste(Arc::new("review".into())),
        ))));
        let _ = window.update(Message::Edit(EditMessage::Undo));
        let _ = window.update(Message::PageAction(PageAction::RotateRight));
        assert!(window.before_close(true).is_some());
        assert_eq!(window.resume_close(), None);
        let State::Ready(viewer) = &window.state else {
            unreachable!()
        };
        assert!(viewer.edit.has_draft());
        assert!(!viewer.edit.history.can_undo());
        let _ = window.update(Message::Edit(EditMessage::CommitText));
        assert!(window.before_close(false).is_some());
        assert_eq!(window.resume_close(), None, "document edit still in flight");
        let _ = window.update(Message::Viewer(PdfMessage::Commented(Err("failed".into()))));
        assert_eq!(window.resume_close(), None, "the failure must stay visible");
        let State::Ready(viewer) = &window.state else {
            unreachable!()
        };
        assert!(viewer.edit.has_draft());
        assert_eq!(
            viewer.edit.text.as_ref().unwrap().content.text().trim(),
            "review"
        );
        assert!(!viewer.edit.history.can_undo());
    }

    fn paste_in(window: &mut PdfWindow, text: &str) {
        use iced::widget::text_editor::{Action as Input, Edit};
        let _ = window.update(Message::Edit(EditMessage::TextAction(Input::Edit(
            Edit::Paste(Arc::new(text.into())),
        ))));
    }

    /// A window with a comment for the PDF sent off and no answer yet.
    fn saving_window() -> PdfWindow {
        use crate::pdf::viewer::editing::Destination;
        let mut window = text_window();
        choose_comment(&mut window);
        let _ = window.update(Message::Edit(EditMessage::ChooseDestination(Some(
            Destination::Pdf,
        ))));
        paste_in(&mut window, "review");
        let _ = window.update(Message::Edit(EditMessage::CommitText));
        assert!(window.viewer_mut().unwrap().edit.comments.busy());
        window
    }

    fn press() -> Message {
        Message::Viewer(PdfMessage::Press {
            x: 300.,
            y: 300.,
            clicks: 1,
        })
    }

    #[test]
    fn a_slow_comment_save_says_so_until_it_is_done() {
        let saving = crate::fl!("markup-comment-saving");
        let mut window = saving_window();
        // A fast save says nothing, not even to a click that came too early.
        let since = window.comment_since.unwrap();
        let _ = window.update(press());
        assert!(window.notice.is_none());
        let _ = window.update(Message::CommentSlow(since));
        assert_eq!(window.notice.as_ref(), Some(&saving));
        window.comment_since = since.checked_sub(COMMENT_SLOW);
        window.dismiss_notice(&saving);
        assert_eq!(window.notice.as_ref(), Some(&saving), "still true");
        // The reader can close it. It comes back for input that is ignored.
        for input in [
            press(),
            Message::Edit(EditMessage::Undo),
            Message::Edit(EditMessage::SetTool(Tool::Comment)),
        ] {
            let _ = window.update(Message::DismissNotice);
            let _ = window.update(Message::Viewer(PdfMessage::NextPage));
            let _ = window.update(Message::Edit(EditMessage::Copied(None)));
            assert!(window.notice.is_none());
            let _ = window.update(input);
            assert_eq!(window.notice.as_ref(), Some(&saving));
        }
        let _ = window.update(Message::Viewer(PdfMessage::Commented(Ok(()))));
        assert!(window.notice.is_none());
        let _ = window.update(Message::CommentSlow(since));
        assert!(window.notice.is_none(), "the timer of a finished save");
        let viewer = window.viewer_mut().unwrap();
        assert!(viewer.edit.history.can_undo() && viewer.edit.text.is_none());
    }

    #[test]
    fn a_page_change_under_way_does_not_mention_comments() {
        let mut window = text_window();
        let _ = window.update(Message::PageAction(PageAction::RotateRight));
        assert!(window.viewer_mut().unwrap().edit.awaiting_changes());
        let _ = window.update(press());
        assert!(window.notice.is_none() && window.comment_since.is_none());
    }

    #[test]
    fn a_slow_save_leaves_an_earlier_error_until_it_goes() {
        let mut window = saving_window();
        window.notice = Some("Save failed".to_owned());
        let since = window.comment_since.unwrap();
        let _ = window.update(Message::CommentSlow(since));
        assert_eq!(window.notice.as_deref(), Some("Save failed"));
        window.comment_since = since.checked_sub(COMMENT_SLOW);
        window.dismiss_notice("Save failed");
        assert_eq!(window.notice, Some(crate::fl!("markup-comment-saving")));
    }

    #[test]
    fn a_failed_comment_keeps_its_target_and_is_recorded_once_after_a_revision() {
        let mut window = saving_window();
        window.comment_since = Instant::now().checked_sub(COMMENT_SLOW);
        for ignored in [
            press(),
            Message::Edit(EditMessage::SetTool(Tool::Comment)),
            Message::Edit(EditMessage::Undo),
        ] {
            let _ = window.update(ignored);
        }
        paste_in(&mut window, "lost");
        let _ = window.update(Message::Viewer(PdfMessage::Commented(Err("full".into()))));
        let notice = window.notice.clone().unwrap();
        assert!(notice.contains("full"));
        paste_in(&mut window, " revised");
        let draft = window.viewer_mut().unwrap().edit.text.as_ref().unwrap();
        assert_eq!(draft.content.text().trim_end(), "review revised");
        assert_eq!(draft.page, 0);
        assert_eq!(
            draft.annotation.rect,
            apochromatic_pdf::geometry::Rect::new(50., 50., 240., 96.)
        );
        let _ = window.update(Message::Edit(EditMessage::CommitText));
        let _ = window.update(Message::Viewer(PdfMessage::Commented(Ok(()))));
        let history = &mut window.viewer_mut().unwrap().edit.history;
        assert!(history.undo().is_some() && !history.can_undo());
    }

    #[test]
    fn copy_marks_rejects_results_from_before_a_pdf_or_local_edit() {
        let mut window = text_window();
        for revision in [(0, 1), (1, 0)] {
            let stale = Message::MarksCopied(revision, Ok(("stale".into(), 1)));
            assert_eq!(window.update(stale).units(), 0);
            assert!(window.notice.take().is_some());
        }
        let _ = window.update(Message::PageAction(PageAction::RotateRight));
        assert_eq!(window.update(Message::CopyMarks).units(), 0);
        assert!(window.notice.take().is_some());
        let _ = window.update(Message::Edit(EditMessage::OpenNote));
        let State::Ready(viewer) = &window.state else {
            unreachable!()
        };
        assert!(viewer.edit.text.is_none());
    }

    #[test]
    fn a_new_save_takes_down_what_the_last_one_failed_with() {
        let mut window = text_window();
        for generation in 1..3 {
            window.save_generation = generation;
            let _ = window.autosave(generation);
            assert!(window.notice.is_none());
            let _ = window.update(Message::Saved(generation, Err(failure(None))));
            assert!(window.notice.is_some());
        }
        // Something else said meanwhile stays.
        window.notice = Some("Other".to_owned());
        window.save_generation = 3;
        let _ = window.autosave(3);
        assert_eq!(window.notice.as_deref(), Some("Other"));
    }

    #[test]
    fn a_close_waits_for_the_pdf_save_and_allows_cancelling_if_it_fails() {
        let mut window = text_window();
        window.save_generation = 1;
        assert!(window.before_close(false).is_some());
        assert_eq!(window.resume_close(), None);
        let _ = window.update(Message::Saved(1, Err(failure(None))));
        assert!(window.failed_close.is_some());
        assert_eq!(window.resume_close(), None);
        let _ = window.update(Message::DiscardChanges(false));
        assert_eq!(window.resume_close(), None);
        assert!(window.before_close(true).is_some());
        let _ = window.update(Message::Saved(1, Ok(())));
        assert_eq!(window.resume_close(), Some(true));
        assert!(window.before_close(true).is_none());
    }

    fn failure(conflict: Option<Conflict>) -> SaveError {
        SaveError {
            aside: false,
            reason: "read-only file".into(),
            conflict,
        }
    }

    #[test]
    fn retry_after_a_failed_close_waits_for_the_new_save() {
        let mut window = text_window();
        window.save_generation = 1;
        assert!(window.before_close(true).is_some());
        let _ = window.update(Message::Saved(1, Err(failure(None))));
        for _ in 0..2 {
            let _ = window.update(Message::RetrySave);
            assert!(window.failed_close.is_none());
            assert_eq!(window.saving, 1);
            assert_eq!(window.update(Message::RetrySave).units(), 0);
            assert_eq!(window.resume_close(), None);
            let _ = window.update(Message::Saved(1, Err(failure(None))));
            assert!(window.failed_close.is_some());
            assert_eq!(window.saved_generation, 0);
        }
        let _ = window.update(Message::RetrySave);
        let _ = window.update(Message::Saved(1, Ok(())));
        assert_eq!(window.resume_close(), Some(true));
        assert_eq!(window.saved_generation, 1);
    }

    #[test]
    fn a_failed_close_can_keep_the_edits_in_a_copy() {
        let mut window = text_window();
        window.save_generation = 1;
        assert!(window.before_close(false).is_some());
        let _ = window.update(Message::Saved(1, Err(failure(None))));
        let _ = window.update(Message::SaveCopy);
        assert!(window.copying);
        assert_eq!(window.update(Message::RetrySave).units(), 0);
        let _ = window.update(Message::DiscardChanges(true));
        assert_eq!(window.resume_close(), None);
        let _ = window.update(Message::CopySaved(1, Err("disk full".into())));
        assert!(window.failed_close.is_some() && window.copy_error.is_some());
        assert_eq!(window.resume_close(), None);
        assert_eq!(window.saved_generation, 0);
        let _ = window.update(Message::SaveCopy);
        assert!(window.copying && window.copy_error.is_none());
        let _ = window.update(Message::CopySaved(1, Ok("other.pdf".into())));
        assert_eq!(window.resume_close(), Some(false));
        assert_eq!(window.saved_generation, 1);
        assert!(window.take_effects().is_empty());
    }

    #[test]
    fn retry_cannot_overwrite_an_outside_change() {
        let mut window = text_window();
        window.save_generation = 1;
        assert!(window.before_close(false).is_some());
        let _ = window.update(Message::Saved(1, Err(failure(None))));
        let _ = window.update(Message::RetrySave);
        let _ = window.update(Message::Saved(1, Err(failure(Some(Conflict::Changed)))));
        assert_eq!(window.update(Message::RetrySave).units(), 0);
        assert_eq!(window.saving, 0);
        assert_eq!(window.resume_close(), None);
        assert_eq!(window.conflict, Some(Conflict::Changed));
        assert!(window.failed_close.is_none());
    }

    #[test]
    fn a_conflict_keeps_asking_until_the_edits_are_somewhere() {
        for conflict in [Conflict::Changed, Conflict::Missing, Conflict::Unreadable] {
            let mut window = text_window();
            window.save_generation = 1;
            let refused = || Message::Saved(1, Err(failure(Some(conflict))));
            let _ = window.update(refused());
            assert_eq!(window.conflict, Some(conflict));
            assert_eq!(window.resume_close(), None);
            // Put off, it stays a notice until the window closes.
            assert!(window.shortcut(Action::Escape).is_some());
            assert!(window.conflict.is_none() && window.notice.take().is_some());
            let _ = window.update(refused());
            assert!(window.conflict.is_none() && window.notice.take().is_some());
            for quitting in [false, true] {
                assert!(window.before_close(quitting).is_some());
                let _ = window.update(refused());
                assert_eq!(window.conflict, Some(conflict));
                assert!(window.before_close(quitting).is_some());
                assert_eq!(window.resume_close(), None);
                let _ = window.update(Message::DiscardChanges(false));
                assert_eq!(window.resume_close(), None);
                assert!(window.saved_generation < window.save_generation);
            }
            // A copy that fails changes nothing.
            assert!(window.before_close(true).is_some());
            let _ = window.update(refused());
            let _ = window.update(Message::SaveCopy);
            assert!(window.copying);
            assert_eq!(window.update(Message::SaveCopy).units(), 0);
            let _ = window.update(Message::DiscardChanges(true));
            assert_eq!(window.resume_close(), None, "not while it is written");
            let _ = window.update(Message::CopySaved(1, Err("full".into())));
            assert!(window.copy_error.is_some() && window.conflict == Some(conflict));
            let _ = window.update(Message::SaveCopy);
            let _ = window.update(Message::CopySaved(1, Ok("copy.pdf".into())));
            assert_eq!(window.resume_close(), Some(true));
            assert!(window.before_close(true).is_none());
            assert!(window.take_effects().is_empty());
        }
    }

    #[test]
    fn a_version_set_aside_is_named_even_after_putting_the_conflict_off() {
        let mut window = text_window();
        window.save_generation = 1;
        window.conflict_seen = true;
        let mut error = failure(Some(Conflict::Changed));
        error.aside = true;
        let _ = window.update(Message::Saved(1, Err(error)));
        assert_eq!(window.conflict, Some(Conflict::Changed));
        assert_eq!(window.copy_error.as_deref(), Some("read-only file"));
    }

    #[test]
    fn what_was_typed_comes_back_when_the_document_refuses_it() {
        let mut window = text_window();
        choose_comment(&mut window);
        let _ = window.update(Message::Edit(EditMessage::ChooseDestination(Some(
            crate::pdf::viewer::editing::Destination::Pdf,
        ))));
        for _ in 0..2 {
            let refused = PdfMessage::Secured(Err("changed".into()));
            let _ = window.update(Message::Viewer(refused));
            assert!(window.notice.take().is_some());
            let State::Ready(viewer) = &window.state else {
                unreachable!()
            };
            assert!(viewer.edit.text.is_some(), "the draft stays");
        }
        assert!(window.save_generation == 0);
    }

    #[test]
    fn work_goes_on_in_the_copy() {
        let mut window = text_window();
        window.save_generation = 1;
        let _ = window.update(Message::Saved(1, Err(failure(Some(Conflict::Changed)))));
        let _ = window.update(Message::SaveCopy);
        let _ = window.update(Message::CopySaved(1, Ok("copy.pdf".into())));
        assert!(matches!(
            window.take_effects().as_slice(),
            [Effect::Open(paths)] if paths == &[PathBuf::from("copy.pdf")]
        ));
        assert_eq!(window.resume_close(), Some(false));
    }

    #[test]
    fn a_copy_without_the_last_edit_closes_nothing() {
        let mut window = text_window();
        window.save_generation = 1;
        assert!(window.before_close(false).is_some());
        let _ = window.update(Message::Saved(1, Err(failure(Some(Conflict::Changed)))));
        let _ = window.update(Message::SaveCopy);
        window.save_generation = 2;
        let _ = window.update(Message::CopySaved(1, Ok("copy.pdf".into())));
        assert_eq!(window.resume_close(), None);
        assert!(window.notice.is_some() && window.take_effects().is_empty());
        assert!(window.saved_generation < 2);
    }

    #[test]
    fn a_draft_is_finished_before_the_copy() {
        let mut window = text_window();
        window.save_generation = 1;
        choose_comment(&mut window);
        let _ = window.update(Message::Edit(EditMessage::ChooseDestination(Some(
            crate::pdf::viewer::editing::Destination::Pdf,
        ))));
        paste_in(&mut window, "draft");
        assert!(window.viewer_mut().unwrap().edit.has_draft());
        let _ = window.update(Message::Saved(1, Err(failure(Some(Conflict::Changed)))));
        assert_eq!(window.update(Message::SaveCopy).units(), 0);
        assert!(!window.copying && window.notice.is_some());
        let viewer = window.viewer_mut().unwrap();
        assert!(viewer.edit.has_draft());
    }

    #[test]
    fn copies_never_take_a_name_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Review.pdf");
        let first = write_copy(&path, b"one").unwrap();
        let second = write_copy(&path, b"two").unwrap();
        assert_eq!(first, dir.path().join("Review (edited).pdf"));
        assert_eq!(second, dir.path().join("Review (edited) 2.pdf"));
        assert_eq!(std::fs::read(first).unwrap(), b"one");
        assert_eq!(std::fs::read(second).unwrap(), b"two");
    }

    #[test]
    fn redactions_are_not_applied_while_text_is_being_marked() {
        let mut window = text_window();
        for ask in [
            Message::ConfirmRedactions(true),
            Message::PageAction(PageAction::Redact),
        ] {
            window.notice = None;
            let _ = window.shortcut(Action::SelectAll);
            let _ = window.update(Message::Edit(EditMessage::SetTool(Tool::Redact)));
            let _ = window.update(ask.clone());
            assert!(!window.redact_confirm && window.notice.is_some());
            assert!(window.can_undo().0);
            // Escape takes the marks back.
            assert!(window.shortcut(Action::Escape).is_some());
            assert!(!window.can_undo().0);
            assert!(window.shortcut(Action::Escape).is_none());
            let _ = window.update(ask);
            assert!(std::mem::take(&mut window.redact_confirm));
        }
    }

    #[test]
    fn marks_are_not_copied_while_text_is_being_marked() {
        let mut window = text_window();
        let _ = window.shortcut(Action::SelectAll);
        let tool = Tool::Notation(crate::pdf::notation::Notation::Underline);
        let _ = window.update(Message::Edit(EditMessage::SetTool(tool)));
        assert_eq!(window.update(Message::CopyMarks).units(), 0);
        assert!(window.notice.take().is_some());
        let _ = window.shortcut(Action::Escape);
        assert_ne!(window.update(Message::CopyMarks).units(), 0);
        assert!(window.notice.is_none());
    }

    #[test]
    fn escape_takes_back_a_copy_that_waits() {
        let mut window = text_window();
        let _ = window.shortcut(Action::SelectAll);
        let _ = window.shortcut(Action::Copy);
        window.viewer_mut().unwrap().selection = None;
        assert!(window.shortcut(Action::Escape).is_some());
        assert!(window.shortcut(Action::Escape).is_none());
    }

    #[test]
    fn many_changes_wait_for_one_list_and_one_timer() {
        let mut window = text_window();
        window.markup_bar = true;
        assert_eq!(window.perform_request(Request::Changed).units(), 2);
        for _ in 0..3 {
            assert_eq!(window.perform_request(Request::Changed).units(), 0);
        }
        // What was listed is out of date, and what was timed not the last.
        assert_eq!(window.update(Message::NotesLoaded(Vec::new())).units(), 1);
        assert_eq!(window.update(Message::NotesLoaded(Vec::new())).units(), 0);
        assert_eq!(window.save_generation, 4);
        let _ = window.update(Message::AutosaveDue(1));
        assert!(window.autosave_due.is_some());
        let _ = window.update(Message::AutosaveDue(4));
        assert!(window.autosave_due.is_none());
        assert_eq!(window.perform_request(Request::Changed).units(), 2);
    }
}
