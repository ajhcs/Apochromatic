//! Threads around an engine: one document thread per open document, which
//! owns the (non-`Send`) document, and a shared render pool that turns page
//! displays into bitmaps and text layouts. Results arrive as futures.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use futures_channel::{mpsc as stream, oneshot};

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::engine::{
    Base, Bitmap, CropBox, Document, Engine, Error, ExportOptions, Form, Growth, Lifted, Link,
    Metadata, OutlineItem, PageDisplay, RemovedPage, Result, SearchHit,
};
use crate::geometry::{PixelRect, Quad, Rect, Size};
use crate::reading::PageText;

const DISPLAY_CACHE_PAGES: usize = 48;
/// How long a slow request waits for a page request to overtake it.
const SLOW_GRACE: Duration = Duration::from_millis(2);
/// How long nothing is drawn before what helps drawing again is let go.
const REST: Duration = Duration::from_secs(5);
/// How often the window hears of pages laid out after opening.
const GROWN_EVERY: Duration = Duration::from_millis(250);

/// Marks work as no longer wanted. Cancelled jobs are skipped and their
/// futures resolve to `Err(Canceled)`.
#[derive(Debug, Clone, Default)]
pub struct Ticket(Arc<AtomicBool>);

impl Ticket {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub use oneshot::Canceled;

type Job = Box<dyn FnOnce() + Send>;

struct QueuedJob {
    priority: u32,
    sequence: u64,
    ticket: Ticket,
    job: Job,
}

impl PartialEq for QueuedJob {
    fn eq(&self, other: &Self) -> bool {
        (self.priority, self.sequence) == (other.priority, other.sequence)
    }
}

impl Eq for QueuedJob {}

impl PartialOrd for QueuedJob {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QueuedJob {
    /// Lowest priority value first, then oldest first.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        Reverse((self.priority, self.sequence)).cmp(&Reverse((other.priority, other.sequence)))
    }
}

/// Worker threads shared by all documents. They end when the last document
/// lets go of the pool; what still waits is then not done.
pub struct RenderPool {
    jobs: Arc<Jobs>,
    sequence: AtomicU64,
}

struct Jobs {
    /// `None` once the pool is gone.
    queue: Mutex<Option<BinaryHeap<QueuedJob>>>,
    available: Condvar,
    work: Mutex<Work>,
}

/// What the threads have been doing.
#[derive(Default)]
struct Work {
    running: usize,
    /// When the last job ended, until the pool has rested after it.
    ended: Option<Instant>,
}

impl Work {
    /// How long until the pool may rest, if it is to.
    fn rests_in(&self) -> Option<Duration> {
        let ended = self.ended.filter(|_| self.running == 0)?;
        Some(REST.saturating_sub(ended.elapsed()))
    }
}

impl Jobs {
    fn run(&self) {
        loop {
            let queued = {
                let mut queue = self.queue.lock().unwrap();
                loop {
                    let Some(jobs) = queue.as_mut() else { return };
                    match jobs.pop() {
                        Some(queued) if queued.ticket.is_cancelled() => continue,
                        Some(queued) => {
                            self.work.lock().unwrap().running += 1;
                            break queued;
                        }
                        None => {}
                    }
                    let rests_in = self.work.lock().unwrap().rests_in();
                    queue = match rests_in {
                        None => self.available.wait(queue).unwrap(),
                        Some(Duration::ZERO) => {
                            self.work.lock().unwrap().ended = None;
                            drop(queue);
                            crate::mupdf_store::shrink();
                            self.queue.lock().unwrap()
                        }
                        Some(left) => self.available.wait_timeout(queue, left).unwrap().0,
                    };
                }
            };
            (queued.job)();
            let mut work = self.work.lock().unwrap();
            work.running -= 1;
            work.ended = Some(Instant::now());
        }
    }
}

impl Drop for RenderPool {
    fn drop(&mut self) {
        // The jobs are dropped after the lock.
        let _waiting = self.jobs.queue.lock().unwrap().take();
        self.jobs.available.notify_all();
    }
}

impl RenderPool {
    pub fn new(threads: usize) -> Arc<Self> {
        let jobs = Arc::new(Jobs {
            queue: Mutex::new(Some(BinaryHeap::new())),
            available: Condvar::new(),
            work: Mutex::default(),
        });
        for index in 0..threads.max(1) {
            let jobs = Arc::clone(&jobs);
            std::thread::Builder::new()
                .name(format!("render-{index}"))
                .spawn(move || jobs.run())
                .expect("spawn render thread");
        }
        Arc::new(Self {
            jobs,
            sequence: AtomicU64::new(0),
        })
    }

    /// One thread fewer than the machine has, at most six.
    pub fn default_threads() -> usize {
        std::thread::available_parallelism()
            .map_or(2, |count| count.get().saturating_sub(1))
            .clamp(1, 6)
    }

    /// Whether no job is waiting for a worker.
    pub fn is_idle_queue(&self) -> bool {
        let queue = self.jobs.queue.lock().unwrap();
        queue.as_ref().is_none_or(BinaryHeap::is_empty)
    }

    fn submit<T: Send + 'static>(
        &self,
        priority: u32,
        ticket: Ticket,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> oneshot::Receiver<T> {
        let (sender, receiver) = oneshot::channel();
        let job_ticket = ticket.clone();
        let job: Job = Box::new(move || {
            if !job_ticket.is_cancelled() {
                let _ = sender.send(work());
            }
        });
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed);
        if let Some(queue) = self.jobs.queue.lock().unwrap().as_mut() {
            queue.push(QueuedJob {
                priority,
                sequence,
                ticket,
                job,
            });
        }
        self.jobs.available.notify_one();
        receiver
    }

    /// Renders `area` of a page at `scale`. Lower `priority` runs first.
    pub fn render(
        &self,
        display: Arc<dyn PageDisplay>,
        scale: f32,
        area: PixelRect,
        priority: u32,
        ticket: Ticket,
    ) -> oneshot::Receiver<Result<Bitmap>> {
        self.submit(priority, ticket, move || display.render(scale, area))
    }

    /// The text of a page in reading order.
    pub fn text(
        &self,
        display: Arc<dyn PageDisplay>,
        priority: u32,
        ticket: Ticket,
    ) -> oneshot::Receiver<Result<PageText>> {
        self.submit(priority, ticket, move || {
            Ok(PageText::new(&display.text()?, display.size()))
        })
    }
}

/// What the UI needs to lay out a document.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentInfo {
    pub page_sizes: Vec<Size>,
    pub page_labels: Vec<Option<String>>,
    pub title: Option<String>,
    /// The document can only be looked at; every edit fails.
    pub read_only: bool,
    pub form: Form,
    /// Empty until loaded with `DocumentHandle::outline`, which can be slow
    /// for large documents.
    pub outline: Vec<OutlineItem>,
    /// Whether that seems worth waiting for.
    pub has_outline: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    Ready(DocumentInfo),
    NeedsPassword,
}

/// Pages laid out since the document opened, or since the last of these.
#[derive(Debug, Clone, PartialEq)]
pub struct Grown {
    /// The index of the first of them.
    pub first: usize,
    pub page_sizes: Vec<Size>,
    pub page_labels: Vec<Option<String>>,
    /// Pages known before that look different now.
    pub changed: Vec<usize>,
    /// Every page is known now. Links and the outline may be more complete
    /// than before.
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SearchEvent {
    /// Matches on one page; pages without matches are skipped.
    Matches {
        page: usize,
        quads: Vec<Quad>,
    },
    /// Pages searched so far, out of the total.
    Progress {
        searched: usize,
        total: usize,
    },
    Finished,
}

/// Find in the viewer navigates whole words and wrapped phrases. It can
/// display a new match immediately and needs no updates for empty pages.
#[derive(Debug, Clone, PartialEq)]
pub enum FindEvent {
    Matches { page: usize, hits: Vec<SearchHit> },
    Finished,
}

enum SearchOutput {
    Quads(stream::UnboundedSender<SearchEvent>),
    Hits(stream::UnboundedSender<FindEvent>),
    Batches(stream::UnboundedSender<Vec<FindEvent>>, FindBatch),
}

/// Send the first two matching pages immediately so Next works at once.
/// Thereafter update at most once per frame unless 32 pages are waiting.
#[derive(Default)]
struct FindBatch {
    pending: Vec<FindEvent>,
    sent: usize,
    last: Option<Instant>,
}

impl FindBatch {
    fn page(&mut self, page: usize, hits: Vec<SearchHit>, now: Instant) -> Option<Vec<FindEvent>> {
        if !hits.is_empty() {
            self.pending.push(FindEvent::Matches { page, hits });
        }
        // Check the deadline even on pages with no results.
        if self.pending.is_empty()
            || (self.sent >= 2
                && self.pending.len() < 32
                && self
                    .last
                    .is_some_and(|last| now - last < Duration::from_millis(16)))
        {
            return None;
        }
        self.last = Some(now);
        self.sent += 1;
        Some(std::mem::take(&mut self.pending))
    }

    fn finish(mut self) -> Vec<FindEvent> {
        self.pending.push(FindEvent::Finished);
        self.pending
    }
}

/// A change to a page's annotations or form fields.
#[derive(Debug, Clone)]
pub enum Edit {
    Add(Annotation, Option<StampContent>),
    Update(Annotation, Option<StampContent>),
    Remove(String),
    Restore(Removed),
    SetField { id: i32, value: String },
}

/// A page after an edit: everything the UI shows of it, rebuilt.
#[derive(Clone)]
pub struct Edited {
    pub page: usize,
    pub display: Arc<dyn PageDisplay>,
    pub annotations: Vec<Annotation>,
    pub fields: Vec<Field>,
    /// Set when the edit removed an annotation, to undo it with.
    pub removed: Option<Removed>,
}

impl std::fmt::Debug for Edited {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Edited(page {})", self.page)
    }
}

/// A change to the document's pages. Page numbers are those before the
/// change.
#[derive(Debug, Clone)]
pub enum PageEdit {
    /// Turns pages clockwise by quarter turns; negative turns go back.
    Rotate {
        pages: Vec<usize>,
        quarter_turns: i32,
    },
    /// Takes pages out; the outcome holds them, to put back.
    Remove(Vec<usize>),
    /// Puts removed pages back, each at its index, lowest first.
    Restore(Vec<(usize, RemovedPage)>),
    /// Puts pages in a new order: `order[i]` is the page that goes to `i`.
    Reorder(Vec<usize>),
    InsertBlank {
        at: usize,
        size: Size,
    },
    /// Inserts every page of a PDF.
    Insert {
        at: usize,
        bytes: Arc<Vec<u8>>,
    },
    /// Crops pages to a rect in page space.
    Crop {
        pages: Vec<usize>,
        rect: Rect,
    },
    /// Gives pages back the crop boxes they had.
    SetCrop(Vec<(usize, CropBox)>),
    /// Applies every redaction mark. Cannot be undone.
    ApplyRedactions,
}

/// What a page edit returned, to undo it with.
#[derive(Debug, Clone, PartialEq)]
pub enum PageOutcome {
    Done,
    /// The removed pages with the index each had, lowest first.
    Removed(Vec<(usize, RemovedPage)>),
    Inserted {
        at: usize,
        count: usize,
    },
    /// The crop boxes the pages had.
    Cropped(Vec<(usize, CropBox)>),
    /// How many redaction marks were applied.
    Redacted(usize),
}

/// The document after a page edit.
#[derive(Debug, Clone)]
pub struct Restructured {
    pub info: DocumentInfo,
    pub outcome: PageOutcome,
}

/// Writes a saved document's bytes to its file.
pub type Writer = Box<dyn FnOnce(&[u8]) -> std::result::Result<(), String> + Send>;

/// Whether the file is still as the [`Writer`] left it.
pub type Confirm = Box<dyn FnOnce() -> bool + Send>;

/// Annotations of every page that has any.
pub type DocumentAnnotations = Vec<(usize, Vec<Annotation>)>;

/// One comment may target a selection on many pages. Only the pages on
/// screen will need new display lists after the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentAction {
    Add,
    Remove,
    Update,
}

pub type CommentTargets = Arc<[(usize, Annotation)]>;

/// A page's annotations and form fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageMarkup {
    pub annotations: Vec<Annotation>,
    pub fields: Vec<Field>,
}

enum Request {
    Markup(usize, oneshot::Sender<Result<PageMarkup>>),
    AllAnnotations(oneshot::Sender<Result<DocumentAnnotations>>),
    Edit(usize, Box<Edit>, oneshot::Sender<Result<Edited>>),
    Comments(CommentAction, CommentTargets, oneshot::Sender<Result<()>>),
    Save(Writer, Confirm, oneshot::Sender<Result<()>>),
    SaveCopy(Writer, oneshot::Sender<Result<()>>),
    Pages(PageEdit, oneshot::Sender<Result<Restructured>>),
    Extract(Vec<usize>, oneshot::Sender<Result<Vec<u8>>>),
    Lift(usize, String, oneshot::Sender<Result<Lifted>>),
    Draft(
        usize,
        Box<Annotation>,
        bool,
        oneshot::Sender<Result<Arc<dyn PageDisplay>>>,
    ),
    AnnotationLayer(usize, oneshot::Sender<Result<Arc<dyn PageDisplay>>>),
    Metadata(oneshot::Sender<Metadata>),
    Export(ExportOptions, Writer, oneshot::Sender<Result<()>>),
    Authenticate(String, oneshot::Sender<Result<Option<DocumentInfo>>>),
    Display(usize, oneshot::Sender<Result<Arc<dyn PageDisplay>>>),
    Links(usize, oneshot::Sender<Result<Vec<Link>>>),
    Outline(oneshot::Sender<Result<Vec<OutlineItem>>>),
    Growth(usize, stream::UnboundedSender<Grown>),
    Settled(oneshot::Sender<Result<usize>>),
    Search {
        needle: String,
        ticket: Ticket,
        events: SearchOutput,
    },
}

/// A cheap, cloneable handle to a document thread. The thread ends when the
/// last handle is dropped.
#[derive(Clone)]
pub struct DocumentHandle {
    requests: mpsc::Sender<Request>,
}

impl std::fmt::Debug for DocumentHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DocumentHandle")
    }
}

impl DocumentHandle {
    /// Starts a document thread and opens `path` on it.
    pub fn open(
        engine: Arc<dyn Engine>,
        path: PathBuf,
    ) -> (Self, oneshot::Receiver<Result<Opened>>) {
        let (requests, receiver) = mpsc::channel();
        let (opened_sender, opened) = oneshot::channel();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        std::thread::Builder::new()
            .name(format!("doc-{name}"))
            .spawn(move || {
                let document = match engine.open(&path) {
                    Ok(document) => document,
                    Err(error) => {
                        let _ = opened_sender.send(Err(error));
                        return;
                    }
                };
                let mut thread = DocumentThread::new(document, engine, path);
                let _ = opened_sender.send(if thread.document.needs_password() {
                    Ok(Opened::NeedsPassword)
                } else {
                    thread.info().map(Opened::Ready)
                });
                thread.run(receiver);
            })
            .expect("spawn document thread");
        (Self { requests }, opened)
    }

    fn request<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Request) -> oneshot::Receiver<T> {
        let (sender, receiver) = oneshot::channel();
        let _ = self.requests.send(make(sender));
        receiver
    }

    /// Resolves to `Ok(None)` when the password is wrong.
    pub fn authenticate(
        &self,
        password: String,
    ) -> oneshot::Receiver<Result<Option<DocumentInfo>>> {
        self.request(|sender| Request::Authenticate(password, sender))
    }

    pub fn display(&self, page: usize) -> oneshot::Receiver<Result<Arc<dyn PageDisplay>>> {
        self.request(|sender| Request::Display(page, sender))
    }

    pub fn links(&self, page: usize) -> oneshot::Receiver<Result<Vec<Link>>> {
        self.request(|sender| Request::Links(page, sender))
    }

    pub fn outline(&self) -> oneshot::Receiver<Result<Vec<OutlineItem>>> {
        self.request(Request::Outline)
    }

    /// The pages laid out after the first `known`, as they come. Ends once
    /// every page is known; without a word when those were all of them.
    pub fn growth(&self, known: usize) -> stream::UnboundedReceiver<Grown> {
        let (events, receiver) = stream::unbounded();
        let _ = self.requests.send(Request::Growth(known, events));
        receiver
    }

    /// The number of pages, once every page is laid out.
    pub fn settled(&self) -> oneshot::Receiver<Result<usize>> {
        self.request(Request::Settled)
    }

    pub fn markup(&self, page: usize) -> oneshot::Receiver<Result<PageMarkup>> {
        self.request(|sender| Request::Markup(page, sender))
    }

    /// Annotations on every page that has any.
    pub fn all_annotations(&self) -> oneshot::Receiver<Result<DocumentAnnotations>> {
        self.request(Request::AllAnnotations)
    }

    /// Applies an edit and re-parses the page.
    pub fn edit(&self, page: usize, edit: Edit) -> oneshot::Receiver<Result<Edited>> {
        self.request(|sender| Request::Edit(page, Box::new(edit), sender))
    }

    /// Applies all targets in one turn, so a save cannot capture half a comment.
    pub fn comments(
        &self,
        action: CommentAction,
        targets: CommentTargets,
    ) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::Comments(action, targets, sender))
    }

    /// Saves every edit so far: `write` puts the bytes in place, then the
    /// document is opened again from its file, so later saves build on
    /// what is on disk.
    pub fn save(&self, write: Writer) -> oneshot::Receiver<Result<()>> {
        self.save_confirmed(write, Box::new(|| true))
    }

    /// Like `save`, for a file other programs may replace: `confirm` is
    /// asked once the document is open again. If it is another version by
    /// then, the save failed and the edits wait as after a failed write.
    pub fn save_confirmed(&self, write: Writer, confirm: Confirm) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::Save(write, confirm, sender))
    }

    /// Writes the document with every edit so far somewhere else. For the
    /// file it came from, the edits stay unsaved.
    pub fn save_copy(&self, write: Writer) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::SaveCopy(write, sender))
    }

    /// Changes the pages. Every page's display and markup must be fetched
    /// again afterwards.
    pub fn pages(&self, edit: PageEdit) -> oneshot::Receiver<Result<Restructured>> {
        self.request(|sender| Request::Pages(edit, sender))
    }

    /// The document information: title, author, dates and so on.
    pub fn metadata(&self) -> oneshot::Receiver<Metadata> {
        self.request(Request::Metadata)
    }

    /// The page split for moving annotation `id` on screen.
    pub fn lift(&self, page: usize, id: String) -> oneshot::Receiver<Result<Lifted>> {
        self.request(|sender| Request::Lift(page, id, sender))
    }

    /// Annotation `annotation.id` as `annotation` has it, alone on a
    /// transparent page, for showing it while its handles are dragged.
    /// `fresh` starts from the annotation as the document has it.
    pub fn draft(
        &self,
        page: usize,
        annotation: Annotation,
        fresh: bool,
    ) -> oneshot::Receiver<Result<Arc<dyn PageDisplay>>> {
        self.request(|sender| Request::Draft(page, Box::new(annotation), fresh, sender))
    }

    /// The annotations of `page` alone, on a transparent page.
    pub fn annotation_layer(&self, page: usize) -> oneshot::Receiver<Result<Arc<dyn PageDisplay>>> {
        self.request(|sender| Request::AnnotationLayer(page, sender))
    }

    /// A new PDF with copies of `pages`, in that order.
    pub fn extract(&self, pages: Vec<usize>) -> oneshot::Receiver<Result<Vec<u8>>> {
        self.request(|sender| Request::Extract(pages, sender))
    }

    /// Writes the document, rewritten with `options`, through `write`.
    pub fn export(&self, options: ExportOptions, write: Writer) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::Export(options, write, sender))
    }

    /// Streams matches page by page from the first page. Cancelling the
    /// ticket stops the search.
    pub fn search(&self, needle: String, ticket: Ticket) -> stream::UnboundedReceiver<SearchEvent> {
        let (events, receiver) = stream::unbounded();
        let _ = self.requests.send(Request::Search {
            needle,
            ticket,
            events: SearchOutput::Quads(events),
        });
        receiver
    }

    /// Like `search`, with one hit per occurrence and no progress messages.
    pub fn find(&self, needle: String, ticket: Ticket) -> stream::UnboundedReceiver<FindEvent> {
        let (events, receiver) = stream::unbounded();
        let _ = self.requests.send(Request::Search {
            needle,
            ticket,
            events: SearchOutput::Hits(events),
        });
        receiver
    }

    /// Like `find`, grouping frequent updates to avoid a redraw per page.
    pub fn find_batches(
        &self,
        needle: String,
        ticket: Ticket,
    ) -> stream::UnboundedReceiver<Vec<FindEvent>> {
        let (events, receiver) = stream::unbounded();
        let _ = self.requests.send(Request::Search {
            needle,
            ticket,
            events: SearchOutput::Batches(events, FindBatch::default()),
        });
        receiver
    }
}

struct ActiveSearch {
    needle: String,
    ticket: Ticket,
    events: SearchOutput,
    next_page: usize,
}

impl ActiveSearch {
    fn cancelled(&self) -> bool {
        self.ticket.is_cancelled()
            || match &self.events {
                SearchOutput::Quads(sender) => sender.is_closed(),
                SearchOutput::Hits(sender) => sender.is_closed(),
                SearchOutput::Batches(sender, _) => sender.is_closed(),
            }
    }
}

/// Who hears of new pages, and how many they know of.
struct Watcher {
    events: stream::UnboundedSender<Grown>,
    known: usize,
    /// When they were last told anything.
    told: Option<Instant>,
}

/// What the output of a save was made from: whether it adds to a file that
/// was sound, and what became of that file.
#[derive(Clone, Copy)]
struct Made {
    sound: bool,
    base: Base,
}

struct DocumentThread {
    document: Box<dyn Document>,
    engine: Arc<dyn Engine>,
    path: PathBuf,
    /// The password that unlocked the document, to open it again.
    password: Option<String>,
    /// The document as last saved, if writing it failed.
    unwritten: Option<Vec<u8>>,
    /// The document as last saved does not open. `document` is no longer
    /// what a save can build on, so nothing more is changed or written.
    unreadable: bool,
    /// The annotations of pages with unsaved edits. `document` can lose
    /// them when another program writes into the file it reads from.
    edited: BTreeMap<usize, Vec<Annotation>>,
    /// The page and id of each annotation those edits were about.
    touched: BTreeSet<(usize, String)>,
    /// Pages came, went or changed places since the last save.
    moved: bool,
    displays: HashMap<usize, Arc<dyn PageDisplay>>,
    recent: VecDeque<usize>,
    search: Option<ActiveSearch>,
    /// A page to prepare once nothing else waits: the one after the last
    /// page shown.
    prefetch: Option<usize>,
    /// There may be pages not laid out yet.
    growing: bool,
    /// Pages the window has to ask for again.
    changed: Vec<usize>,
    watcher: Option<Watcher>,
}

impl DocumentThread {
    fn new(document: Box<dyn Document>, engine: Arc<dyn Engine>, path: PathBuf) -> Self {
        Self {
            growing: document.read_only(),
            changed: Vec::new(),
            watcher: None,
            document,
            engine,
            path,
            password: None,
            unwritten: None,
            unreadable: false,
            edited: BTreeMap::new(),
            touched: BTreeSet::new(),
            moved: false,
            displays: HashMap::new(),
            recent: VecDeque::new(),
            search: None,
            prefetch: None,
        }
    }

    fn info(&self) -> Result<DocumentInfo> {
        let count = self.document.page_count()?;
        let page_sizes = self.document.page_sizes()?;
        Ok(DocumentInfo {
            page_sizes,
            page_labels: (0..count)
                .map(|index| self.document.page_label(index))
                .collect(),
            title: self.document.title(),
            read_only: self.document.read_only(),
            form: self.document.form(),
            outline: Vec::new(),
            has_outline: self.document.has_outline(),
        })
    }

    fn display(&mut self, page: usize) -> Result<Arc<dyn PageDisplay>> {
        if let Some(display) = self.displays.get(&page) {
            let display = Arc::clone(display);
            self.recent.retain(|recent| *recent != page);
            self.recent.push_back(page);
            return Ok(display);
        }
        let display = self.document.display(page)?;
        self.displays.insert(page, Arc::clone(&display));
        self.recent.push_back(page);
        while self.recent.len() > DISPLAY_CACHE_PAGES {
            if let Some(oldest) = self.recent.pop_front() {
                self.displays.remove(&oldest);
            }
        }
        Ok(display)
    }

    fn markup(&self, page: usize) -> Result<PageMarkup> {
        if self.is_lost()
            && let Some(annotations) = self.edited.get(&page)
        {
            return Ok(PageMarkup {
                annotations: annotations.clone(),
                fields: self.document.fields(page).unwrap_or_default(),
            });
        }
        Ok(PageMarkup {
            annotations: self.document.annotations(page)?,
            fields: self.document.fields(page)?,
        })
    }

    fn edit(&mut self, page: usize, edit: Edit) -> Result<Edited> {
        self.editable()?;
        let touched = match &edit {
            Edit::Add(annotation, _) | Edit::Update(annotation, _) => Some(annotation.id.clone()),
            Edit::Remove(id) => Some(id.clone()),
            Edit::Restore(_) | Edit::SetField { .. } => None,
        };
        let mut removed = None;
        match &edit {
            Edit::Add(annotation, content) => {
                self.document
                    .add_annotation(page, annotation, content.as_ref())?
            }
            Edit::Update(annotation, content) => {
                self.document
                    .update_annotation(page, annotation, content.as_ref())?
            }
            Edit::Remove(id) => removed = Some(self.document.remove_annotation(page, id)?),
            Edit::Restore(removed) => self.document.restore_annotation(page, removed)?,
            Edit::SetField { id, value } => self.document.set_field(page, *id, value)?,
        }
        // The cached display shows the page as it was.
        self.displays.remove(&page);
        self.recent.retain(|recent| *recent != page);
        let display = self.display(page)?;
        let PageMarkup {
            annotations,
            fields,
        } = self.markup(page)?;
        self.edited.insert(page, annotations.clone());
        self.touched.extend(touched.map(|id| (page, id)));
        Ok(Edited {
            page,
            display,
            annotations,
            fields,
            removed,
        })
    }

    fn comments(&mut self, action: CommentAction, targets: &[(usize, Annotation)]) -> Result<()> {
        self.editable()?;
        if action == CommentAction::Update && targets.len() != 1 {
            return Err(Error::Engine("Expected one comment to update".into()));
        }
        let mut removed = Vec::new();
        for (index, (page, mark)) in targets.iter().enumerate() {
            self.displays.remove(page);
            self.recent.retain(|recent| recent != page);
            let result = match action {
                CommentAction::Add => self.document.add_annotation(*page, mark, None),
                CommentAction::Remove => self
                    .document
                    .remove_annotation(*page, &mark.id)
                    .map(|item| removed.push((*page, item))),
                CommentAction::Update => self.document.update_annotation(*page, mark, None),
            };
            if let Err(error) = result {
                // Restore the prefix in reverse order. On failure the viewer
                // keeps the draft and no change goes onto the undo stack.
                if action == CommentAction::Add {
                    for (previous, added) in targets[..index].iter().rev() {
                        self.document.remove_annotation(*previous, &added.id)?;
                    }
                }
                for (previous, item) in removed.iter().rev() {
                    self.document.restore_annotation(*previous, item)?;
                }
                return Err(error);
            }
        }
        for (page, mark) in targets {
            self.touched.insert((*page, mark.id.clone()));
            if let Ok(annotations) = self.document.annotations(*page) {
                self.edited.insert(*page, annotations);
            }
        }
        Ok(())
    }

    /// MuPDF's incremental saves assume the output is appended to the file
    /// it opened, so after writing, reopen from that file. A failed write
    /// has no such file, and MuPDF counts the changes as saved all the same.
    /// Keep the output for the next save and go on from it, or that save
    /// would write nothing or a damaged file.
    fn save(&mut self, write: Writer, confirm: Confirm) -> Result<()> {
        if !self.unreadable && self.unwritten.is_none() && !self.has_edits() {
            return Ok(());
        }
        self.editable()?;
        let (bytes, made) = if self.document.has_changes() {
            let (bytes, made) = self.output()?;
            (bytes, Some(made))
        } else if let Some(bytes) = self.unwritten.take() {
            (bytes, None)
        } else {
            return Ok(());
        };
        if let Err(error) = write(&bytes) {
            self.keep(bytes, made)?;
            return Err(Error::Write(error));
        }
        let reopened = self.engine.open(&self.path);
        let reopened = reopened.and_then(|document| self.unlocked(document));
        if !confirm() {
            self.keep(bytes, made)?;
            return Err(Error::Write("the file was replaced".into()));
        }
        self.unwritten = None;
        match reopened {
            Ok(document) => {
                self.document = document;
                self.edited.clear();
                self.touched.clear();
                self.moved = false;
                Ok(())
            }
            Err(_) => {
                self.unwritten = Some(bytes);
                self.unreadable = true;
                Err(Error::SavedUnreadable)
            }
        }
    }

    fn save_copy(&mut self, write: Writer) -> Result<()> {
        if !self.unreadable && (self.unwritten.is_none() || self.document.has_changes()) {
            self.editable()?;
            let (bytes, made) = self.output()?;
            // What does not open is still worth a copy.
            let _ = self.keep(bytes, Some(made));
        }
        let bytes = self.unwritten.as_deref().ok_or(Error::Overwritten)?;
        write(bytes).map_err(Error::Write)
    }

    fn output(&mut self) -> Result<(Vec<u8>, Made)> {
        let sound = self.document.is_sound();
        let saved = self.document.save();
        match (saved, self.document.base()) {
            (_, Base::Lost) | (Err(_), Base::Continued) => Err(self.lose()),
            (saved, base) => Ok((saved?, Made { sound, base })),
        }
    }

    /// Goes on from what could not be written. MuPDF reads the open file as
    /// it needs it. If another program wrote into that same file, the output
    /// may lack the edits or mix both versions.
    fn keep(&mut self, bytes: Vec<u8>, made: Option<Made>) -> Result<()> {
        let reopened = self.engine.open_bytes(&bytes);
        let reopened = reopened.and_then(|document| self.unlocked(document));
        if let Ok(document) = &reopened
            && made.is_some_and(|made| !self.is_whole(document.as_ref(), made))
        {
            return Err(self.lose());
        }
        self.unwritten = Some(bytes);
        match reopened {
            Ok(document) => {
                self.document = document;
                Ok(())
            }
            Err(_) => {
                self.unreadable = true;
                Err(Error::SavedUnreadable)
            }
        }
    }

    /// Whether `other`, opened from the output, has the edits and the pages
    /// they were made on.
    fn is_whole(&self, other: &dyn Document, Made { sound, base }: Made) -> bool {
        // Only what was edited here: other marks may have changed outside. A
        // document that is written anew may name them differently.
        let edits = !sound
            || self.edited.iter().all(|(page, marks)| {
                let Ok(found) = other.annotations(*page) else {
                    return false;
                };
                let ids = self.touched.iter().filter(|(at, _)| at == page);
                ids.map(|(_, id)| id).all(|id| {
                    let contents = |marks: &[Annotation]| {
                        let mark = marks.iter().find(|mark| mark.id == *id);
                        mark.map(|mark| mark.contents.clone())
                    };
                    contents(&found) == contents(marks)
                })
            });
        let count = other.page_count();
        // MuPDF repairs a file when it first meets a broken part, so this
        // looks at the pages before it asks.
        edits
            && count == self.document.page_count()
            && match base {
                Base::Untouched => !sound || other.is_sound(),
                Base::Continued => {
                    sound
                        && (0..count.unwrap_or(0)).all(|page| other.annotations(page).is_ok())
                        && other.is_sound()
                }
                Base::Lost => false,
            }
    }

    fn has_edits(&self) -> bool {
        self.moved || !self.edited.is_empty() || self.document.has_changes()
    }

    /// Nothing can be saved any more. Only `edited` still has the edits.
    fn lose(&mut self) -> Error {
        self.unwritten = None;
        self.unreadable = true;
        Error::Overwritten
    }

    fn is_lost(&self) -> bool {
        self.unreadable && self.unwritten.is_none()
    }

    fn editable(&mut self) -> Result<()> {
        if self.is_lost() {
            return Err(Error::Overwritten);
        }
        if self.unreadable {
            return Err(Error::SavedUnreadable);
        }
        if self.document.base() == Base::Lost {
            return Err(if self.has_edits() {
                self.lose()
            } else {
                Error::Overwritten
            });
        }
        Ok(())
    }

    fn unlocked(&self, mut document: Box<dyn Document>) -> Result<Box<dyn Document>> {
        if let Some(password) = &self.password
            && !document.authenticate(password)
        {
            return Err(Error::SavedUnreadable);
        }
        Ok(document)
    }

    fn page_edit(&mut self, edit: PageEdit) -> Result<Restructured> {
        self.editable()?;
        // Page numbers change, so nothing cached by number holds.
        if !matches!(edit, PageEdit::Rotate { .. }) {
            self.edited.clear();
            self.touched.clear();
            self.moved = true;
        }
        self.prefetch = None;
        self.displays.clear();
        self.recent.clear();
        if let Some(search) = self.search.take() {
            search.ticket.cancel();
        }
        let outcome = match edit {
            PageEdit::Rotate {
                pages,
                quarter_turns,
            } => {
                for page in pages {
                    self.document.rotate_page(page, quarter_turns)?;
                }
                PageOutcome::Done
            }
            PageEdit::Remove(mut pages) => {
                pages.sort_unstable();
                pages.dedup();
                if pages.len() >= self.document.page_count()? {
                    return Err(Error::Engine("a document needs at least one page".into()));
                }
                let mut removed = Vec::new();
                for page in pages.iter().rev() {
                    removed.push((*page, self.document.remove_page(*page)?));
                }
                removed.reverse();
                PageOutcome::Removed(removed)
            }
            PageEdit::Restore(pages) => {
                for (at, page) in &pages {
                    self.document.restore_page(*at, page)?;
                }
                PageOutcome::Done
            }
            PageEdit::Reorder(order) => {
                if order.len() != self.document.page_count()? {
                    return Err(Error::Engine(
                        "the page order does not match the document".into(),
                    ));
                }
                for (from, to) in crate::pages::moves(&order) {
                    self.document.move_page(from, to)?;
                }
                PageOutcome::Done
            }
            PageEdit::InsertBlank { at, size } => {
                self.document.insert_blank_page(at, size)?;
                PageOutcome::Inserted { at, count: 1 }
            }
            PageEdit::Insert { at, bytes } => {
                let count = self.document.insert_document(at, &bytes)?;
                PageOutcome::Inserted { at, count }
            }
            PageEdit::Crop { pages, rect } => {
                let mut before = Vec::new();
                for page in pages {
                    before.push((page, self.document.crop_page(page, rect)?));
                }
                PageOutcome::Cropped(before)
            }
            PageEdit::SetCrop(crops) => {
                let mut before = Vec::new();
                for (page, crop) in crops {
                    before.push((page, self.document.set_crop_box(page, &crop)?));
                }
                PageOutcome::Cropped(before)
            }
            PageEdit::ApplyRedactions => PageOutcome::Redacted(self.document.apply_redactions()?),
        };
        Ok(Restructured {
            info: self.info()?,
            outcome,
        })
    }

    fn export(&mut self, options: &ExportOptions, write: Writer) -> Result<()> {
        let bytes = self.document.export(options)?;
        write(&bytes).map_err(Error::Engine)
    }

    fn run(&mut self, requests: mpsc::Receiver<Request>) {
        let mut waiting = VecDeque::new();
        // Requests about the whole document, until all of it is laid out.
        let mut held = VecDeque::new();
        let mut closed = false;
        loop {
            // Everything that has arrived, so what to serve first can be
            // chosen.
            loop {
                match requests.try_recv() {
                    Ok(request) => waiting.push_back(request),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        closed = true;
                        break;
                    }
                }
            }
            if self.growing {
                let (whole, rest) = waiting
                    .into_iter()
                    .partition(|request: &Request| request.needs_every_page());
                waiting = rest;
                held.extend::<VecDeque<Request>>(whole);
            } else if !held.is_empty() {
                held.append(&mut waiting);
                waiting = std::mem::take(&mut held);
            }
            // A slow request on its own gets a moment for the page the reader
            // is about to ask for to arrive behind it.
            if waiting.front().is_some_and(Request::is_slow)
                && !waiting.iter().any(Request::is_page_read)
            {
                match requests.recv_timeout(SLOW_GRACE) {
                    Ok(request) => {
                        waiting.push_back(request);
                        continue;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => closed = true,
                }
            }
            if let Some(request) = next_request(&mut waiting) {
                self.handle(request);
            } else if closed && held.is_empty() {
                return;
            } else if self.can_search() {
                self.search_next_page();
            } else if let Some(page) = self.prefetch.take() {
                self.prepare(page);
            } else if self.growing {
                self.grow();
            } else {
                match requests.recv() {
                    Ok(request) => waiting.push_back(request),
                    Err(_) => closed = true,
                }
            }
        }
    }

    /// Whether a search has a page to look at now. One that has seen every
    /// page known so far waits for more, and ends when there are none.
    fn can_search(&self) -> bool {
        self.search.as_ref().is_some_and(|search| {
            !self.growing || search.next_page < self.document.page_count().unwrap_or(0)
        })
    }

    fn grow(&mut self) {
        self.growing = self.document.grow() == Growth::More;
        if !self.growing {
            for page in self.document.outdated() {
                self.displays.remove(&page);
                self.recent.retain(|recent| *recent != page);
                self.changed.push(page);
            }
        }
        self.tell_watcher();
    }

    /// Tells the window about new pages: at once the first time, so it knows
    /// there are more to come, then a few times a second.
    fn tell_watcher(&mut self) {
        let Some(mut watcher) = self.watcher.take() else {
            return;
        };
        let count = self.document.page_count().unwrap_or(watcher.known);
        let nothing_new =
            watcher.told.is_none() && count <= watcher.known && self.changed.is_empty();
        if !self.growing && nothing_new {
            return;
        }
        let due = watcher
            .told
            .is_none_or(|told| told.elapsed() >= GROWN_EVERY);
        if due || !self.growing {
            let first = watcher.known;
            let sizes: Result<Vec<Size>> = (first..count)
                .map(|page| self.document.page_size(page))
                .collect();
            let page_sizes = sizes.unwrap_or_default();
            let last = first + page_sizes.len();
            let sent = watcher.events.unbounded_send(Grown {
                first,
                page_sizes,
                page_labels: (first..last)
                    .map(|page| self.document.page_label(page))
                    .collect(),
                changed: std::mem::take(&mut self.changed),
                finished: !self.growing,
            });
            if sent.is_err() {
                return;
            }
            watcher.known = last;
            watcher.told = Some(Instant::now());
        }
        if self.growing {
            self.watcher = Some(watcher);
        }
    }

    /// Gets a slide ready ahead of being asked for, unless it is cached.
    fn prepare(&mut self, page: usize) {
        if self.displays.contains_key(&page) || !self.document.prefetches() {
            return;
        }
        self.document.prepare(page);
    }

    fn handle(&mut self, request: Request) {
        match request {
            Request::Authenticate(password, reply) => {
                let result = if self.document.authenticate(&password) {
                    self.password = Some(password);
                    self.info().map(Some)
                } else {
                    Ok(None)
                };
                let _ = reply.send(result);
            }
            Request::Display(page, reply) => {
                let display = self.display(page);
                if display.is_ok() && self.document.prefetches() {
                    self.prefetch = Some(page + 1);
                }
                let _ = reply.send(display);
            }
            Request::Links(page, reply) => {
                let _ = reply.send(self.document.links(page));
            }
            Request::Outline(reply) => {
                let _ = reply.send(self.document.outline());
            }
            Request::Growth(known, events) => {
                self.watcher = Some(Watcher {
                    events,
                    known,
                    told: None,
                });
                if !self.growing {
                    self.tell_watcher();
                }
            }
            Request::Settled(reply) => {
                let _ = reply.send(self.document.page_count());
            }
            Request::Markup(page, reply) => {
                let _ = reply.send(self.markup(page));
            }
            Request::AllAnnotations(reply) if self.is_lost() => {
                let pages = self.edited.iter();
                let pages = pages.map(|(page, marks)| (*page, marks.clone()));
                let _ = reply.send(Ok(pages.collect()));
            }
            Request::AllAnnotations(reply) => {
                let result = self.document.page_count().and_then(|count| {
                    let mut pages = Vec::new();
                    for page in 0..count {
                        let annotations = self.document.annotations(page)?;
                        if !annotations.is_empty() {
                            pages.push((page, annotations));
                        }
                    }
                    Ok(pages)
                });
                let _ = reply.send(result);
            }
            Request::Edit(page, edit, reply) => {
                let _ = reply.send(self.edit(page, *edit));
            }
            Request::Comments(action, targets, reply) => {
                let _ = reply.send(self.comments(action, &targets));
            }
            Request::Save(write, confirm, reply) => {
                let _ = reply.send(self.save(write, confirm));
            }
            Request::SaveCopy(write, reply) => {
                let _ = reply.send(self.save_copy(write));
            }
            Request::Pages(edit, reply) => {
                let _ = reply.send(self.page_edit(edit));
            }
            Request::Metadata(reply) => {
                let _ = reply.send(self.document.metadata());
            }
            Request::Lift(page, id, reply) => {
                let _ = reply.send(self.document.lift_annotation(page, &id));
            }
            Request::Draft(page, annotation, fresh, reply) => {
                let _ = reply.send(self.document.draft_annotation(page, &annotation, fresh));
            }
            Request::AnnotationLayer(page, reply) => {
                let _ = reply.send(self.document.annotation_layer(page));
            }
            Request::Extract(pages, reply) => {
                let _ = reply.send(self.document.extract_pages(&pages));
            }
            Request::Export(options, write, reply) => {
                let _ = reply.send(self.export(&options, write));
            }
            Request::Search {
                needle,
                ticket,
                events,
            } => {
                if let Some(previous) = self.search.take() {
                    previous.ticket.cancel();
                }
                self.search = Some(ActiveSearch {
                    needle,
                    ticket,
                    events,
                    next_page: 0,
                });
            }
        }
    }

    fn search_next_page(&mut self) {
        let Some(mut search) = self.search.take() else {
            return;
        };
        if search.cancelled() {
            return;
        }
        let total = self.document.page_count().unwrap_or(0);
        if search.next_page >= total {
            match search.events {
                SearchOutput::Quads(sender) => {
                    let _ = sender.unbounded_send(SearchEvent::Finished);
                }
                SearchOutput::Hits(sender) => {
                    let _ = sender.unbounded_send(FindEvent::Finished);
                }
                SearchOutput::Batches(sender, batch) => {
                    let _ = sender.unbounded_send(batch.finish());
                }
            }
            return;
        }
        let page = search.next_page;
        search.next_page += 1;
        // A full scan longer than the cache would evict the reader's
        // pages. Reuse them without retaining search-only display lists.
        // Keep preparing slides and caching short documents as usual.
        let display = if total > DISPLAY_CACHE_PAGES && !self.document.prefetches() {
            self.displays
                .get(&page)
                .cloned()
                .map_or_else(|| self.document.display(page), Ok)
        } else {
            self.display(page)
        };
        if search.cancelled() {
            return;
        }
        match &search.events {
            SearchOutput::Hits(_) | SearchOutput::Batches(..) => {
                let hits = display
                    .and_then(|display| display.search_hits(&search.needle))
                    .unwrap_or_default();
                if search.cancelled() {
                    return;
                }
                if let SearchOutput::Batches(sender, batch) = &mut search.events {
                    if let Some(updates) = batch.page(page, hits, Instant::now()) {
                        let _ = sender.unbounded_send(updates);
                    }
                } else if !hits.is_empty()
                    && let SearchOutput::Hits(sender) = &search.events
                {
                    let _ = sender.unbounded_send(FindEvent::Matches { page, hits });
                }
            }
            SearchOutput::Quads(sender) => {
                let quads = display
                    .and_then(|display| display.search(&search.needle))
                    .unwrap_or_default();
                if search.cancelled() {
                    return;
                }
                if !quads.is_empty() {
                    let _ = sender.unbounded_send(SearchEvent::Matches { page, quads });
                }
                let _ = sender.unbounded_send(SearchEvent::Progress {
                    searched: search.next_page,
                    total,
                });
            }
        }
        self.search = Some(search);
    }
}

/// Takes the request to serve next from those waiting. Requests keep their
/// order, except that a page's display, links or markup may go ahead of the
/// slow, read only ones before it (outline, every annotation, metadata): they
/// change nothing, so nothing can tell, and the reader is not kept waiting
/// for a table of contents.
fn next_request(waiting: &mut VecDeque<Request>) -> Option<Request> {
    let first = waiting.front()?;
    if !first.is_slow() {
        return waiting.pop_front();
    }
    let urgent = waiting
        .iter()
        .take_while(|request| request.is_slow() || request.is_page_read())
        .position(Request::is_page_read);
    match urgent {
        Some(position) => waiting.remove(position),
        None => waiting.pop_front(),
    }
}

impl Request {
    /// Reads the whole document and changes nothing.
    fn is_slow(&self) -> bool {
        matches!(
            self,
            Self::Outline(_) | Self::AllAnnotations(_) | Self::Metadata(_)
        )
    }

    /// Whether its answer is wrong before every page is laid out.
    fn needs_every_page(&self) -> bool {
        match self {
            Self::AllAnnotations(_) | Self::Settled(_) => true,
            Self::Export(options, ..) => options.pages.is_none(),
            _ => false,
        }
    }

    /// What the reader waits for when a page comes on screen.
    fn is_page_read(&self) -> bool {
        matches!(self, Self::Display(..) | Self::Links(..) | Self::Markup(..))
    }
}

/// Maps a failed or cancelled future result into the engine error type.
pub fn flatten<T>(result: std::result::Result<Result<T>, Canceled>) -> Result<T> {
    result.unwrap_or_else(|_| Err(Error::Closed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_batches_send_the_first_two_pages_then_flush_in_order_on_empty_pages_and_finish() {
        let hits = || {
            vec![SearchHit {
                first: Rect::new(1.0, 1.0, 2.0, 2.0),
                rest: Box::default(),
            }]
        };
        let event = |page| FindEvent::Matches { page, hits: hits() };
        let mut batch = FindBatch::default();
        let now = Instant::now();
        assert_eq!(batch.page(0, vec![], now), None);
        for page in [1, 2] {
            assert_eq!(batch.page(page, hits(), now), Some(vec![event(page)]));
        }
        assert_eq!(batch.page(3, hits(), now), None);
        assert_eq!(batch.page(4, hits(), now), None);
        let later = now + Duration::from_millis(16);
        assert_eq!(batch.page(5, vec![], later), Some(vec![event(3), event(4)]));
        for page in 6..37 {
            assert_eq!(batch.page(page, hits(), later), None);
        }
        assert_eq!(
            batch.page(37, hits(), later),
            Some((6..=37).map(event).collect())
        );
        assert_eq!(batch.page(38, hits(), later), None);
        assert_eq!(batch.page(39, vec![], later), None);
        assert_eq!(batch.finish(), [event(38), FindEvent::Finished]);
    }

    #[test]
    fn the_pool_rests_once_after_its_last_job() {
        let mut work = Work::default();
        assert_eq!(work.rests_in(), None, "nothing was drawn yet");
        work.ended = Some(Instant::now());
        assert!(work.rests_in().is_some_and(|left| left > Duration::ZERO));
        work.running = 1;
        assert_eq!(work.rests_in(), None, "another job goes on");
        work.running = 0;
        work.ended = Instant::now().checked_sub(REST);
        assert!(work.ended.is_none() || work.rests_in() == Some(Duration::ZERO));
    }
}
