//! A window rendering a Markdown, reStructuredText or AsciiDoc file, reloading when it changes; other text files open
//! in its editor.

mod adoc;
mod block;
mod code;
mod commonmark;
mod find;
mod framed;
mod inline;
mod lazy;
mod leaf;
mod page;
mod rst;
mod rule;
mod source;
mod table;
mod tex;
mod viewer;
#[cfg(test)]
mod vim_lines_test;

pub use source::Editing;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use apochromatic_store::versions::{self, Version, VersionStore};
use iced::futures::channel::mpsc;
use iced::widget::image::Handle;
use iced::widget::text_editor::Position;
use iced::widget::{Id, column, container, markdown, operation, scrollable, text, text_input};
use iced::{Center, Element, Fill, Padding, Task, Theme};

use crate::filetype::{self, FileKind};
use crate::info;
use crate::shortcuts::Action;
use crate::ui::resize::{Drag, Width};
use crate::ui::source_editor::{self, Syntax};
use crate::ui::{self, Icon, Type, button, component, style};
use crate::{dialog, portal, print};

use page::Page;

const POLL_INTERVAL: Duration = Duration::from_millis(700);
/// Widest the text runs at the normal size; it grows with the text.
const MAX_WIDTH: f32 = 860.0;
/// Text sizes to step through; `NORMAL_SIZE` is 100%.
const SIZES: &[f32] = &[10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 40.0];
const NORMAL_SIZE: usize = 3;
/// Sizes a document exports at, as (choice id, pixels per point).
const PICTURE_SIZES: &[(&str, f32)] = &[("1", 1.0), ("2", 2.0)];
/// The longest side a picture may have; WebP allows no more.
const PICTURE_SIDE: f32 = 16383.0;
/// The id of the document's pictures, by which a printout finds them,
/// so as not to cut one across two pages.
const PICTURE: Id = Id::new("markdown-picture");
/// The editor's text size against the document's.
const EDITOR_SCALE: f32 = 0.875;

/// The height of an entry of the contents, as in a PDF's sidebar.
const CONTENTS_ROW: f32 = 34.0;
/// A longer document shows its start while the rest is read.
const LONG: usize = 256 * 1024;
/// How much of a long document shows first.
const HEAD: usize = 48 * 1024;
/// How often a jump is made again: the parts it lands on are laid out only then, and may be taller than guessed.
const JUMPS: u8 = 3;

/// What the window shows: a document, laid out, or other text, edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    Rst,
    Asciidoc,
    Tex,
    Text,
}

impl Kind {
    /// It opens laid out, with its source a step away.
    fn laid_out(self) -> bool {
        matches!(self, Self::Markdown | Self::Rst | Self::Asciidoc)
    }

    fn syntax(self) -> Syntax {
        match self {
            Self::Markdown => Syntax::Markdown,
            Self::Rst => Syntax::Rst,
            Self::Asciidoc => Syntax::Asciidoc,
            Self::Tex => Syntax::Tex,
            Self::Text => Syntax::Plain,
        }
    }

    /// The largest file opened. A document edited where it shows may be larger than one read for its text.
    fn largest(self) -> u64 {
        match self {
            Self::Markdown => 8 * source::LARGEST,
            _ => source::LARGEST,
        }
    }
}

/// Something a message hands over once, as messages can be cloned.
pub struct Once<T>(Arc<Mutex<Option<T>>>);

impl<T> std::fmt::Debug for Once<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Once")
    }
}

impl<T> Clone for Once<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Once<T> {
    fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(Some(value))))
    }

    fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// A file read, away from the window.
pub struct Opened {
    text: Arc<str>,
    drawing: Drawing,
    /// The editor of a file that opens in one.
    source: Option<source::Source>,
    /// Only the start of the document; the rest follows.
    part: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded(Result<Once<Opened>, String>),
    /// The colors of a code block are worked out.
    Highlighted(u64, code::Colors),
    FileChanged,
    LinkClicked(String),
    ImageLoaded(String, Option<Picture>),
    UriOpened(Result<(), String>),
    DismissNotice,
    ZoomIn,
    ZoomOut,
    ActualSize,
    /// Lets the text fill the window instead of keeping to its reading
    /// width, or back.
    ToggleFullWidth,
    SearchChanged(String),
    NextMatch,
    PreviousMatch,
    /// How far to scroll to show the current match, or where a link goes, if it is out of view, and how often it was
    /// scrolled to already.
    Reveal(u8, Option<f32>),
    /// Time to see whether what was scrolled to is where it should be.
    Settle(u8),
    /// Shows or hides the table of contents.
    ToggleContents,
    ContentsResized(Drag),
    /// Goes to an entry of the table of contents: a leaf of the document, or a line of the source.
    GoTo(usize),
    ToggleInspector,
    InspectorResized(Drag),
    /// The line between the source and the document moved, giving the source this share of the width.
    SourceSplit(f32),
    /// The line between the source and the document was let go.
    SourceSplitDone,
    /// Handled by the app, as in the other windows.
    ToggleFloatingBars,
    OpenSettings,
    /// The toolbar's open button; the app shows the file dialog.
    Open,
    /// The toolbar's full screen and close buttons, where the window
    /// manager draws no title bar; the app handles them.
    ToggleFullscreen,
    CloseWindow,
    /// Exporting the document as a picture: the dialog and its choices,
    /// the save dialog, and the result.
    Export,
    ExportFormat(&'static str),
    ExportQuality(&'static str),
    ExportSize(&'static str),
    ExportCancel,
    ExportChoose,
    ExportTarget(Result<Option<PathBuf>, String>),
    Exported(Result<PathBuf, String>),
    /// Opens or closes the export button's menu.
    ExportMenu(bool),
    /// Opens or closes the menu of toolbar buttons that do not fit.
    Overflow(bool),
    /// Prints the document, and the result.
    Print,
    PrintFinished(Result<(), String>),
    Source(source_editor::Message),
    /// Shows or hides the Markdown's source beside the document.
    ToggleSource,
    /// Goes back from a web page's source to its pages.
    ShowPages,
    /// A pause after a change has passed: time to save, or to draw the document again.
    Tick,
    /// A save of the editor's revision finished.
    Saved(u64, Result<(), String>),
    /// The versions of the file kept for Revert To.
    Versions(Vec<Version>),
    Revert(Version),
    /// The file's text after a revert, or why it failed.
    Reverted(Result<String, String>),
    /// A drawing finished: its number, the editor's revision it drew, and the document unless it failed.
    Drawn(u64, u64, Once<Drawing>),
    /// A press on a paragraph of the document: its place among the paragraphs, and where in its text.
    Press(usize, usize),
    /// A press in the document beside its paragraphs, which ends editing.
    PressOutside,
    /// What the paragraph being edited asks for, in the editing session given.
    Inline(u64, leaf::Edit),
    /// The format bar makes the paragraphs the selection takes in a heading, list, quote or code block, or takes it off.
    Reformat(u64, block::Format),
    /// The format bar's field for the selection's link address.
    Link(u64, LinkEdit),
    /// A drag from the paragraph being edited reached paragraph `index`, at this shown byte.
    Sweep(u64, usize, usize),
    /// A click on a horizontal rule or a picture, by its place among the paragraphs, which selects it.
    PickWhole(usize),
    /// The format bar makes the empty paragraph being edited a horizontal rule.
    Rule(u64),
    /// The format bar puts a table in place of the empty paragraph being edited.
    InsertTable(u64),
    /// A change from the bar of the table the caret is in.
    Table(u64, table::Edit),
    /// The format bar asks for a picture to put in place of the empty paragraph being edited.
    InsertPicture(u64),
    /// The picture bar asks for another file for the selected picture.
    ReplacePicture(u64),
    /// The file chosen for a new picture or, with `true`, for the selected one.
    PictureChosen(u64, bool, Result<Option<PathBuf>, String>),
    /// A change from the bar of the selected picture.
    Picture(u64, PictureEdit),
    /// A click on the box of the nth of the document's task list items, with how many it has.
    ToggleTask(usize, usize),
}

/// What is done in the format bar's field for a link address.
#[derive(Debug, Clone)]
pub enum LinkEdit {
    Typed(String),
    Apply,
    Remove,
    Cancel,
}

/// What a restyle does to each part of a selection.
enum Restyle {
    Toggle(inline::Toggle),
    Plain,
    Link(Option<String>),
}

/// What the format bar shows for the selection.
#[derive(Debug, Clone)]
struct Formats {
    /// Which styles all of it has, where it can be restyled.
    styles: Option<[bool; 4]>,
    /// The link all of it goes to, where it can be linked.
    link: Option<Option<String>>,
    /// What holds each paragraph it takes in.
    kinds: Vec<block::Kind>,
    /// The address being typed for its link.
    linking: Option<String>,
    /// It offers to make the empty paragraph a horizontal rule.
    rule: bool,
}

/// What the bar of the selected picture does.
#[derive(Debug, Clone)]
pub enum PictureEdit {
    /// The description as typed so far.
    Describe(String),
    /// The description typed is applied.
    Described,
    /// The picture's file opens in a window of its own, to be edited there.
    Open,
}

/// What the bar of the selected picture shows.
#[derive(Debug, Clone)]
struct PictureBar {
    session: u64,
    /// The description, as written or as being typed.
    description: String,
    typing: bool,
    /// The picture is a file here, which can be opened.
    file: bool,
}

/// What the bar of the table the caret is in offers.
#[derive(Debug, Clone, Copy)]
struct TableBar {
    session: u64,
    /// The alignment of the caret's column.
    align: table::Align,
    /// The caret is in the header row, which stays first.
    header: bool,
}

/// A paragraph format on the bar, with its icon and its name.
type Block = (block::Format, Icon, fn() -> String);

/// The paragraph formats the bar offers, in its order.
const BLOCKS: [Block; 5] = [
    (
        block::Format::List(block::List::Bullet),
        Icon::FormatListBulleted,
        || crate::fl!("markdown-format-bullets"),
    ),
    (
        block::Format::List(block::List::Numbered),
        Icon::FormatListNumbered,
        || crate::fl!("markdown-format-numbers"),
    ),
    (
        block::Format::List(block::List::Task),
        Icon::Checklist,
        || crate::fl!("markdown-format-tasks"),
    ),
    (block::Format::Quote, Icon::FormatQuote, || {
        crate::fl!("markdown-format-quote")
    }),
    (block::Format::Code, Icon::CodeBlocks, || {
        crate::fl!("markdown-format-code-block")
    }),
];

/// A paragraph being edited in the document itself.
struct Inline {
    /// Its place among the document's paragraphs, as `inline::leaves` lists them.
    index: usize,
    leaf: inline::Leaf,
    /// The caret and the selection's other end, in the paragraph's text.
    caret: usize,
    anchor: Option<usize>,
    /// Where the caret goes once the paragraph is laid out, coming from the one above or below.
    arrive: Option<leaf::Arrive>,
    session: u64,
    /// The style the next typing takes, after Ctrl+B or the like with nothing selected.
    typing: Option<inline::Style>,
    /// The selection's other end when it reaches into another paragraph: that paragraph's place and the shown byte in it.
    reach: Option<(usize, usize)>,
    /// A press in the paragraph is being dragged, so the others say when the pointer is over them.
    dragging: bool,
    /// The address being typed in the format bar for the selection's link.
    linking: Option<String>,
    /// The description being typed in the bar of the selected picture.
    describing: Option<String>,
    /// A double-click on the empty paragraph asked for the format bar, with nothing selected.
    bar: bool,
}

impl Inline {
    fn selection(&self) -> std::ops::Range<usize> {
        let anchor = self.anchor.unwrap_or(self.caret);
        anchor.min(self.caret)..anchor.max(self.caret)
    }

    /// The first and last ends of a selection that reaches into other paragraphs, as paragraph and shown byte.
    fn ends(&self) -> Option<((usize, usize), (usize, usize))> {
        let (other, offset) = self.reach?;
        let anchor = self.anchor.unwrap_or(self.caret);
        Some(if other > self.index {
            ((self.index, anchor.min(self.caret)), (other, offset))
        } else {
            ((other, offset), (self.index, anchor.max(self.caret)))
        })
    }

    /// The part of paragraph `index`, `length` bytes long, that such a selection takes in, and whether it goes on past its end.
    fn part(&self, index: usize, length: usize) -> Option<(std::ops::Range<usize>, bool)> {
        let ((first, from), (last, to)) = self.ends()?;
        if index < first || index > last {
            return None;
        }
        let start = if index == first { from.min(length) } else { 0 };
        let end = if index == last {
            to.min(length)
        } else {
            length
        };
        Some((start..end.max(start), index != last))
    }
}

/// A text counted and parsed into a document, away from the editor.
#[derive(Debug)]
pub struct Drawing {
    page: Page,
    counts: (usize, usize),
}

impl Drawing {
    fn of(text: &str, kind: Kind, path: &Path) -> Self {
        let page = match kind {
            Kind::Markdown => Page::new(commonmark::parse(text), page::slug),
            Kind::Rst => rst::parse(text, path),
            Kind::Asciidoc => adoc::parse(text, path),
            Kind::Tex => Page {
                outline: tex::outline(text),
                ..Page::default()
            },
            Kind::Text => Page::default(),
        };
        Self {
            page,
            counts: counts(text),
        }
    }
}

/// The export choices, kept for the next export from the window.
#[derive(Debug, Clone)]
struct ExportChoice {
    format: String,
    quality: String,
    size: String,
    open: bool,
}

/// Changes the app applies on the window's behalf.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    OpenPath(PathBuf),
    /// Vim's `:q`: close the window, saving first.
    Close,
    /// The line between the source and the document was let go, leaving the source this share of the width.
    SourceShare(f32),
    /// Show the web page this is the source of.
    ShowPages,
}

pub struct MarkdownWindow {
    path: PathBuf,
    kind: Kind,
    /// The text as last read, until the editor takes over.
    text: Arc<str>,
    /// Only the start of the document is here yet, so it can't be edited.
    loading: bool,
    /// The text being edited: always for text files, for Markdown once its source has shown.
    source: Option<source::Source>,
    /// The source shows; a text file's always does.
    source_shown: bool,
    /// The text is a web page's, which has pages to go back to.
    has_pages: bool,
    editing: Editing,
    editor_id: Id,
    /// A timer is running for the next save or redraw.
    ticking: bool,
    /// The drawing of the edited text under way, if one is.
    drawing: Option<u64>,
    /// Counts the drawings started and the documents shown, so a stale drawing is dropped.
    drawings: u64,
    /// The editor's revision the document shows.
    drawn: u64,
    /// Versions of the file kept for Revert To, shown in the inspector.
    versions: Vec<Version>,
    page: Page,
    /// Which part of the document is in view.
    eye: Rc<lazy::Eye>,
    /// Words and lines in the file, for the inspector.
    counts: (usize, usize),
    error: Option<String>,
    images: HashMap<String, Picture>,
    images_requested: std::collections::HashSet<String>,
    notice: Option<String>,
    effects: Vec<Effect>,
    watching: Arc<AtomicBool>,
    size: usize,
    query: String,
    current: Option<usize>,
    /// The matches in the document.
    found: find::Found,
    /// How many matches there are in the document, or in the source while it shows.
    matches: usize,
    /// The leaf a link or the table of contents goes to.
    goal: Option<usize>,
    /// The table of contents shows.
    contents: bool,
    contents_width: Width,
    contents_eye: Rc<lazy::Eye>,
    highlights: code::Highlights,
    inspector: bool,
    inspector_width: Width,
    /// The source's share of the width beside the document, within limits that depend on the window's width.
    source_share: f32,
    /// The text fills the window rather than keeping to `MAX_WIDTH`.
    full_width: bool,
    /// Whether the window is full screen, for the toolbar's button.
    fullscreen: bool,
    pointer_inside: bool,
    scroll_id: Id,
    search_id: Id,
    /// The format bar's field for a link address.
    link_id: Id,
    export: Option<ExportChoice>,
    export_menu: bool,
    /// The menu of toolbar buttons that do not fit is open.
    overflow_open: bool,
    /// The toolbar last put the search bar in that menu.
    search_in_more: Cell<bool>,
    /// The document's height at the normal text size, measured when the
    /// export dialog opens, for the size it shows.
    export_height: f32,
    /// The theme the window was last drawn in, which pictures are drawn in.
    theme: RefCell<Option<Theme>>,
    /// For drawing the document with no matches marked.
    unmarked: find::Found,
    /// The paragraph being edited in the document, if one is.
    inline: Option<Inline>,
    /// Counts the paragraphs edited, so what one asks for doesn't reach the next.
    sessions: u64,
    /// Escape just ended editing in the document, so the source doesn't take the keyboard.
    escaped: bool,
}

impl Drop for MarkdownWindow {
    fn drop(&mut self) {
        self.watching.store(false, Ordering::Relaxed);
    }
}

/// The start of a long document, up to a blank line.
fn head(text: &str, kind: Kind) -> Option<&str> {
    if text.len() < LONG {
        return None;
    }
    let start = &text[..text.floor_char_boundary(HEAD)];
    // A line is laid out whole, so of a very long one only a part.
    if !kind.laid_out() && !start.bytes().skip(HEAD / 8).any(|byte| byte == b'\n') {
        return Some(&start[..start.floor_char_boundary(HEAD / 8)]);
    }
    let end = if kind.laid_out() {
        start.rfind("\n\n").or_else(|| start.rfind("\n\r\n"))?
    } else {
        start.rfind('\n').unwrap_or(start.len())
    };
    Some(&start[..end])
}

/// Reads and parses the file on a thread; `vim` is given for a file to be edited at once.
fn read(
    path: PathBuf,
    kind: Kind,
    vim: Option<bool>,
) -> mpsc::UnboundedReceiver<Result<Once<Opened>, String>> {
    let (sender, receiver) = mpsc::unbounded();
    std::thread::spawn(move || {
        let too_large =
            std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > kind.largest());
        let text = if too_large {
            Err(crate::fl!("editor-too-large"))
        } else {
            std::fs::read(&path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| String::from_utf8(bytes).map_err(|error| error.to_string()))
        };
        let opened = match text {
            Ok(text) => {
                let text: Arc<str> = text.into();
                if (kind.laid_out() || vim.is_some())
                    && let Some(head) = head(&text, kind)
                {
                    let _ = sender.unbounded_send(Ok(Once::new(Opened {
                        text: "".into(),
                        drawing: Drawing::of(head, kind, &path),
                        source: vim.map(|vim| source::Source::head(head, vim)),
                        part: true,
                    })));
                }
                Ok(Once::new(Opened {
                    drawing: Drawing::of(&text, kind, &path),
                    source: vim.map(|vim| source::Source::new(&text, vim)),
                    text,
                    part: false,
                }))
            }
            Err(error) => Err(error),
        };
        let _ = sender.unbounded_send(opened);
    });
    receiver
}

/// Words and lines in `text`.
fn counts(text: &str) -> (usize, usize) {
    (text.split_whitespace().count(), text.lines().count())
}

fn file_signature(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// Polls the file on a thread and yields when it changes, until `watching`
/// is cleared.
fn watch(path: PathBuf, watching: Arc<AtomicBool>) -> mpsc::UnboundedReceiver<()> {
    let (sender, receiver) = mpsc::unbounded();
    std::thread::Builder::new()
        .name("Apochromatic-markdown-watch".into())
        .spawn(move || {
            let mut last = file_signature(&path);
            while watching.load(Ordering::Relaxed) {
                std::thread::sleep(POLL_INTERVAL);
                let current = file_signature(&path);
                if current != last {
                    last = current;
                    if sender.unbounded_send(()).is_err() {
                        break;
                    }
                }
            }
        })
        .expect("spawn markdown watcher");
    receiver
}

/// Resolves a link or image reference against the document's folder.
/// Web and other scheme URLs return `None`.
fn local_target(document: &Path, reference: &str) -> Option<PathBuf> {
    let reference = reference.split('#').next()?;
    if reference.is_empty() {
        return None;
    }
    if let Some(path) = reference.strip_prefix("file://") {
        return Some(PathBuf::from(path));
    }
    if reference.contains("://") || reference.starts_with("mailto:") {
        return None;
    }
    let base = document.parent().unwrap_or(Path::new("."));
    Some(base.join(reference))
}

/// The file of a picture a document at `document` names. Markdown may name one in any folder here, as it always could,
/// and the others only one in the document's own folder or below; no name may reach out to another machine.
fn picture_file(document: &Path, reference: &str, kind: Kind) -> Option<PathBuf> {
    let path = local_target(document, reference)?;
    let written = path.as_os_str().to_string_lossy();
    let base = document.parent().unwrap_or(Path::new("."));
    if written.starts_with(['/', '\\'])
        && written[1..].starts_with(['/', '\\'])
        && !path.starts_with(base)
    {
        return None;
    }
    if kind == Kind::Markdown {
        return Some(path);
    }
    page::within(base, reference)
}

/// Where each horizontal rule, or with `picture` each picture, is written.
fn whole_ranges(markdown: &str, picture: bool) -> Vec<std::ops::Range<usize>> {
    if picture {
        block::pictures(markdown)
    } else {
        block::rules(markdown)
    }
}

/// How a document at `document` writes the address of the picture at `picked`: from the document's folder when the
/// two share one, with `/` between folders.
fn picture_address(document: &Path, picked: &Path) -> String {
    let folder = document.parent().unwrap_or(Path::new(""));
    let from: Vec<_> = folder.components().collect();
    let to: Vec<_> = picked.components().collect();
    let shared = from
        .iter()
        .zip(&to)
        .take_while(|(one, other)| one == other)
        .count();
    let named = |part: &std::path::Component| part.as_os_str().to_string_lossy().into_owned();
    // Only the root, or a drive, in common: the full path says it best.
    let rooted = to
        .iter()
        .take(shared)
        .all(|part| !matches!(part, std::path::Component::Normal(_)));
    if rooted && picked.is_absolute() {
        let mut written = String::new();
        for part in &to {
            match part {
                std::path::Component::RootDir => written.push('/'),
                std::path::Component::Prefix(prefix) => {
                    written.push_str(&prefix.as_os_str().to_string_lossy())
                }
                other => {
                    if !written.is_empty() && !written.ends_with('/') {
                        written.push('/');
                    }
                    written.push_str(&named(other));
                }
            }
        }
        return written;
    }
    let ups = (shared..from.len()).map(|_| "..".to_owned());
    let downs = to[shared..].iter().map(named);
    ups.chain(downs).collect::<Vec<_>>().join("/")
}

/// The web address a link with no scheme means when it starts with a host name, as in `example.com/page`.
fn web_address(reference: &str) -> Option<String> {
    if reference.contains("://") || reference.starts_with(['/', '.', '#', '~']) {
        return None;
    }
    let host = reference.split(['/', '?', '#']).next()?;
    let labels: Vec<&str> = host.split('.').collect();
    let named = labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label
                    .chars()
                    .all(|letter| letter.is_alphanumeric() || letter == '-')
        })
        && labels.last().is_some_and(|ending| {
            ending.chars().count() >= 2 && ending.chars().all(char::is_alphabetic)
        });
    named.then(|| format!("https://{reference}"))
}

/// A picture in the document and the width it is drawn at, in pixels at
/// the normal text size.
#[derive(Debug, Clone)]
pub struct Picture {
    handle: Handle,
    width: f32,
}

fn load_image(path: PathBuf) -> Option<Picture> {
    match filetype::detect_path(&path).ok()?? {
        FileKind::Image(format) => {
            let decoded = apochromatic_image::decode::decode_file(&path, format).ok()?;
            let frame = decoded.frames.into_iter().next()?;
            Some(Picture {
                width: frame.width as f32,
                handle: Handle::from_rgba(frame.width, frame.height, frame.pixels),
            })
        }
        FileKind::Svg => {
            // Drawn twice as sharp as its own size, for high density screens.
            let svg = apochromatic_image::svg::Svg::parse_file(&path).ok()?;
            let frame = svg.render(2.0).ok()?;
            Some(Picture {
                width: svg.size().0,
                handle: Handle::from_rgba(frame.width, frame.height, frame.pixels),
            })
        }
        _ => None,
    }
}

impl MarkdownWindow {
    /// The notice showing, if any.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Clears the notice if it is still `text`.
    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice.as_deref() == Some(text) {
            self.notice = None;
        }
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub fn inspector_shown(&self) -> bool {
        self.inspector
    }

    /// The words and lines in the file.
    pub fn counts(&self) -> (usize, usize) {
        self.counts
    }

    pub fn open(path: PathBuf, kind: Kind, editing: Editing) -> (Self, Task<Message>) {
        let watching = Arc::new(AtomicBool::new(true));
        let source_share = if editing.share.is_finite() {
            editing.share.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let (highlights, colors) = code::Highlights::new();
        let window = Self {
            path: path.clone(),
            kind,
            text: "".into(),
            loading: kind.laid_out(),
            source: None,
            source_shown: !kind.laid_out(),
            has_pages: false,
            editing,
            editor_id: Id::unique(),
            ticking: false,
            drawing: None,
            drawings: 0,
            drawn: 0,
            versions: Vec::new(),
            page: Page::default(),
            eye: Rc::default(),
            counts: (0, 0),
            error: None,
            images: HashMap::new(),
            images_requested: Default::default(),
            notice: None,
            effects: Vec::new(),
            watching: Arc::clone(&watching),
            size: NORMAL_SIZE,
            query: String::new(),
            current: None,
            found: find::Found::default(),
            matches: 0,
            goal: None,
            contents: false,
            contents_width: component::SIDE_SHEET_RESIZE,
            contents_eye: Rc::default(),
            highlights,
            inspector: false,
            inspector_width: component::SIDE_SHEET_RESIZE,
            source_share,
            full_width: false,
            fullscreen: false,
            pointer_inside: true,
            scroll_id: Id::unique(),
            search_id: Id::unique(),
            link_id: Id::unique(),
            export: None,
            export_menu: false,
            overflow_open: false,
            search_in_more: Cell::new(false),
            export_height: 0.0,
            theme: RefCell::new(None),
            unmarked: find::Found::default(),
            inline: None,
            sessions: 0,
            escaped: false,
        };
        let load = window.load();
        let changes = Task::run(watch(path, watching), |()| Message::FileChanged);
        let colors = Task::run(colors, |(key, colors)| Message::Highlighted(key, colors));
        (window, Task::batch([load, changes, colors]))
    }

    fn load(&self) -> Task<Message> {
        // A file that opens in the editor has it made with the reading, as a long one takes a while.
        let edited = !self.kind.laid_out() && self.source.is_none();
        let vim = edited.then_some(self.editing.vim);
        Task::run(read(self.path.clone(), self.kind, vim), Message::Loaded)
    }

    /// The document can be edited where it shows.
    fn editable(&self) -> bool {
        self.kind == Kind::Markdown && !self.loading
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The editor's font and keys, from Settings.
    pub fn set_editing(&mut self, editing: Editing) {
        if let Some(source) = &mut self.source {
            source.editor.set_vim(editing.vim);
        }
        self.editing = editing;
    }

    /// Starts saving edits not yet in the file, as the window closes.
    pub fn flush(&mut self) -> Option<Task<Message>> {
        self.source
            .as_ref()
            .is_some_and(source::Source::unsaved)
            .then(|| self.save())
    }

    /// Saves edits not yet in the file before returning, as Apochromatic quits.
    pub fn flush_now(&mut self) {
        if !self.source.as_ref().is_some_and(source::Source::unsaved) {
            return;
        }
        let Some((text, revision, keep)) = self.start_save() else {
            return;
        };
        let Some(source) = &mut self.source else {
            return;
        };
        let result = source.writer.write(&self.path, &text, revision, keep);
        source.saved(revision, &result);
    }

    /// Starts a save of the editor's text, without the empty paragraph Enter leaves for the caret.
    fn start_save(&mut self) -> Option<(Arc<str>, u64, bool)> {
        let empty = self
            .inline
            .as_ref()
            .map(|inline| inline.leaf.clone())
            .filter(inline::Leaf::is_empty);
        let source = self.source.as_mut()?;
        let (mut text, revision, keep) = source.start_save();
        if let Some(change) = empty.and_then(|leaf| leaf.remove_empty(&text)) {
            let mut without = text.to_string();
            without.replace_range(change.range, &change.text);
            text = without.into();
            source.written = Some(text.clone());
        }
        Some((text, revision, keep))
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Offers the pages of the web page this is the source of, and says so
    /// when it is shown because the page shows nothing.
    pub fn offer_pages(&mut self, none_shown: bool) {
        self.has_pages = true;
        if none_shown {
            self.notice = Some(crate::fl!("editor-page-shows-nothing"));
        }
    }

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
    }

    fn zoom(&self) -> f32 {
        SIZES[self.size] / SIZES[NORMAL_SIZE]
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded(Ok(opened)) => match opened.take() {
                Some(opened) => self.loaded(opened),
                None => Task::none(),
            },
            Message::Highlighted(key, colors) => {
                self.highlights.ready(key, colors);
                Task::none()
            }
            Message::Loaded(Err(error)) => {
                self.error = Some(error);
                Task::none()
            }
            Message::FileChanged => self.load(),
            Message::Source(message) => {
                // Working in the source ends editing in the document.
                let stop = self.stop_inline();
                let Some(source) = &mut self.source else {
                    return stop;
                };
                if matches!(message, source_editor::Message::Vim(_)) {
                    source.said = None;
                }
                let events = source.editor.update(message);
                Task::batch([stop, self.edited(events)])
            }
            Message::Press(index, offset) => {
                let task = self.press(index, offset);
                if let Some(inline) = &mut self.inline {
                    inline.dragging = true;
                }
                task
            }
            Message::Sweep(session, index, offset) => {
                let reach = self.swept(index, offset);
                if let Some(reach) = reach
                    && let Some(inline) = &mut self.inline
                    && inline.session == session
                    && inline.dragging
                    && index != inline.index
                {
                    inline.reach = Some(reach);
                }
                Task::none()
            }
            Message::PickWhole(index) => Task::batch([self.pick_whole(index), self.show_caret()]),
            Message::ToggleTask(nth, count) => self.toggle_task(nth, count),
            Message::Rule(session) => {
                if self.in_session(session) {
                    Task::batch([self.insert_rule(), self.show_caret()])
                } else {
                    Task::none()
                }
            }
            Message::InsertTable(session) => {
                if self.in_session(session) {
                    Task::batch([self.insert_table(), self.show_caret()])
                } else {
                    Task::none()
                }
            }
            Message::Table(session, edit) => {
                if self.in_session(session) {
                    Task::batch([self.edit_table(edit), self.show_caret()])
                } else {
                    Task::none()
                }
            }
            Message::InsertPicture(session) => self.choose_picture(session, false),
            Message::ReplacePicture(session) => self.choose_picture(session, true),
            Message::PictureChosen(session, replace, chosen) => {
                if !self.in_session(session) {
                    return Task::none();
                }
                match chosen {
                    Ok(Some(path)) if replace => {
                        let address = picture_address(&self.path, &path);
                        self.rewrite_picture(move |picture| picture.address = address)
                    }
                    Ok(Some(path)) => Task::batch([self.insert_picture(&path), self.show_caret()]),
                    Ok(None) => Task::none(),
                    Err(error) => {
                        self.notice = Some(error);
                        Task::none()
                    }
                }
            }
            Message::Picture(session, edit) => {
                if self.in_session(session) {
                    self.picture_edit(edit)
                } else {
                    Task::none()
                }
            }
            Message::PressOutside => self.stop_inline(),
            Message::Inline(session, edit) => {
                if self.in_session(session) {
                    Task::batch([self.inline_edit(edit), self.show_caret()])
                } else {
                    Task::none()
                }
            }
            Message::Reformat(session, format) => {
                if self.in_session(session) {
                    Task::batch([self.reformat(format), self.show_caret()])
                } else {
                    Task::none()
                }
            }
            Message::Link(session, edit) => {
                if self.in_session(session) {
                    self.link_edit(edit)
                } else {
                    Task::none()
                }
            }
            Message::ToggleSource => self.toggle_source(),
            Message::ShowPages => {
                // The pages are made of the file, so it is written first;
                // the text stays when it cannot be.
                self.flush_now();
                match self.flush() {
                    Some(save) => save,
                    None => {
                        self.effects.push(Effect::ShowPages);
                        Task::none()
                    }
                }
            }
            Message::Drawn(drawing, revision, document) => {
                self.drawn(drawing, revision, document.take())
            }
            Message::Tick => {
                self.ticking = false;
                let mut tasks = vec![self.load_pictures_if_due()];
                if self.source.as_ref().is_some_and(source::Source::save_due) {
                    tasks.push(self.save());
                }
                tasks.push(self.schedule());
                Task::batch(tasks)
            }
            Message::Saved(revision, result) => {
                if let Some(source) = &mut self.source {
                    source.saved(revision, &result);
                }
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::batch([self.load_versions(), self.schedule()])
            }
            Message::Versions(versions) => {
                self.versions = versions;
                Task::none()
            }
            Message::Revert(version) => self.revert(version),
            Message::Reverted(Ok(text)) => {
                let text: Arc<str> = text.into();
                if let Some(source) = &mut self.source {
                    source.reload(&text);
                    source.written = Some(text.clone());
                    // The text replaced is kept as a version too.
                    source.kept = true;
                }
                let task = self.show(&text, true);
                self.resync();
                if self.source.is_none() {
                    self.text = text;
                }
                Task::batch([task, self.load_versions()])
            }
            Message::Reverted(Err(error)) => {
                self.notice = Some(error);
                Task::none()
            }
            Message::ImageLoaded(url, picture) => {
                match picture {
                    Some(picture) => {
                        self.images.insert(url, picture);
                    }
                    None => {
                        self.images.remove(&url);
                    }
                }
                Task::none()
            }
            Message::LinkClicked(url) => {
                if let Some(name) = url.strip_prefix('#') {
                    let anchors = &self.page.anchors;
                    let found = anchors
                        .get(name)
                        .or_else(|| anchors.get(page::slug(name).as_str()));
                    return match found {
                        Some(leaf) => self.go_to(*leaf),
                        None => Task::none(),
                    };
                }
                let local = local_target(&self.path, &url);
                // A link such as `example.com` is a file only when there is one.
                let web =
                    web_address(&url).filter(|_| local.as_ref().is_none_or(|path| !path.exists()));
                match (local, web) {
                    (_, Some(web)) => Task::perform(portal::open_uri(web), Message::UriOpened),
                    (Some(path), None) => {
                        self.effects.push(Effect::OpenPath(path));
                        Task::none()
                    }
                    (None, None) => Task::perform(portal::open_uri(url), Message::UriOpened),
                }
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::UriOpened(result) => {
                self.notice = result.err();
                Task::none()
            }
            Message::ZoomIn => {
                self.size = (self.size + 1).min(SIZES.len() - 1);
                self.reveal()
            }
            Message::ZoomOut => {
                self.size = self.size.saturating_sub(1);
                self.reveal()
            }
            Message::ToggleFullWidth => {
                self.full_width = !self.full_width;
                Task::none()
            }
            Message::ActualSize => {
                self.size = NORMAL_SIZE;
                self.reveal()
            }
            Message::SearchChanged(query) => {
                if self.source_shown
                    && let Some(source) = &mut self.source
                {
                    self.current = source.match_from_cursor(&query);
                    if let Some(current) = self.current {
                        source.select_match(&query, current);
                    }
                    self.matches = source.matches(&query).len();
                    self.query = query;
                    return Task::none();
                }
                self.current = (!query.trim().is_empty()).then_some(0);
                self.query = query;
                self.search();
                self.reveal()
            }
            Message::NextMatch => self.step_match(1),
            Message::PreviousMatch => self.step_match(-1),
            Message::Reveal(jumps, Some(y)) => {
                let scroll = operation::scroll_to(
                    self.scroll_id.clone(),
                    scrollable::AbsoluteOffset { x: 0.0, y },
                );
                if jumps >= JUMPS {
                    return scroll;
                }
                let laid_out = || std::thread::sleep(Duration::from_millis(30));
                let settle = Task::perform(crate::image::editor::spawn(laid_out), move |_| {
                    Message::Settle(jumps + 1)
                });
                Task::batch([scroll, settle])
            }
            Message::Reveal(_, None) => Task::none(),
            Message::Settle(jumps) => self.jump(jumps),
            Message::ToggleContents => {
                self.contents = !self.contents;
                Task::none()
            }
            Message::ContentsResized(drag) => {
                self.contents_width.drag(drag);
                Task::none()
            }
            Message::GoTo(place) => {
                if self.kind.laid_out() {
                    return self.go_to(place);
                }
                if let Some(source) = &mut self.source {
                    let at = Position {
                        line: place.min(source.editor.line_count().saturating_sub(1)),
                        column: 0,
                    };
                    source.editor.select(at, at);
                }
                operation::focus(self.editor_id.clone())
            }
            Message::ToggleInspector => {
                self.inspector = !self.inspector;
                self.load_versions()
            }
            Message::InspectorResized(drag) => {
                self.inspector_width.drag_left_edge(drag);
                Task::none()
            }
            Message::SourceSplit(share) => {
                self.source_share = share;
                Task::none()
            }
            Message::SourceSplitDone => {
                self.effects.push(Effect::SourceShare(self.source_share));
                Task::none()
            }
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow => Task::none(),
            Message::Export => {
                if self.page.items.is_empty() || self.loading {
                    return Task::none();
                }
                self.export_height = self.measure().unwrap_or(0.0);
                let choice = self.export.get_or_insert_with(|| ExportChoice {
                    format: "png".to_owned(),
                    quality: crate::image::editor::DEFAULT_QUALITY_CHOICE.to_owned(),
                    size: PICTURE_SIZES[1].0.to_owned(),
                    open: false,
                });
                choice.open = true;
                Task::none()
            }
            Message::ExportFormat(format) => {
                if let Some(choice) = &mut self.export {
                    choice.format = format.to_owned();
                }
                Task::none()
            }
            Message::ExportQuality(quality) => {
                if let Some(choice) = &mut self.export {
                    choice.quality = quality.to_owned();
                }
                Task::none()
            }
            Message::ExportSize(size) => {
                if let Some(choice) = &mut self.export {
                    choice.size = size.to_owned();
                }
                Task::none()
            }
            Message::ExportCancel => {
                if let Some(choice) = &mut self.export {
                    choice.open = false;
                }
                Task::none()
            }
            Message::ExportChoose => {
                let Some(choice) = &mut self.export else {
                    return Task::none();
                };
                choice.open = false;
                let name = crate::image::editor::export_name(&self.path, &choice.format);
                Task::perform(
                    dialog::save_file(crate::fl!("export-title"), name),
                    Message::ExportTarget,
                )
            }
            Message::ExportTarget(Ok(Some(target))) => self.export_to(target),
            Message::ExportTarget(Ok(None)) => Task::none(),
            Message::ExportTarget(Err(error)) => {
                self.notice = Some(crate::fl!(
                    "export-dialog-failed",
                    error = error.to_string()
                ));
                Task::none()
            }
            Message::Exported(result) => {
                self.notice = Some(match result {
                    Ok(path) => crate::fl!("export-done", path = path.display().to_string()),
                    Err(error) => error,
                });
                Task::none()
            }
            Message::ExportMenu(open) => {
                self.export_menu = open;
                Task::none()
            }
            Message::Overflow(open) => {
                self.overflow_open = open;
                Task::none()
            }
            Message::Print => self.print(),
            Message::PrintFinished(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::none()
            }
        }
    }

    /// Moves to the next or previous match, going round at the ends.
    fn step_match(&mut self, step: isize) -> Task<Message> {
        if self.source_shown
            && let Some(source) = &mut self.source
        {
            let found = source.matches(&self.query).len();
            self.matches = found;
            if found == 0 {
                return Task::none();
            }
            let current = self.current.unwrap_or(0) as isize;
            let current = (current + step).rem_euclid(found as isize) as usize;
            self.current = Some(current);
            source.select_match(&self.query, current);
            return Task::none();
        }
        let found = self.matches;
        if found == 0 {
            return Task::none();
        }
        let current = self.current.unwrap_or(0) as isize;
        self.current = Some((current + step).rem_euclid(found as isize) as usize);
        self.reveal()
    }

    /// The file's text, read at first or again after it changed.
    fn loaded(&mut self, opened: Opened) -> Task<Message> {
        let Opened {
            text,
            drawing,
            source: made,
            part,
        } = opened;
        if part {
            // A document read again shows as it was until all of it is here.
            if !self.kind.laid_out() && self.source.is_none() {
                self.source = made;
                self.loading = true;
                self.put(drawing);
                return operation::focus(self.editor_id.clone());
            }
            if self.loading {
                self.put(drawing);
            }
            return self.request_pictures();
        }
        let mut focus = Task::none();
        let mut made = made;
        if self.loading
            && let Some(head) = &self.source
            && let Some(whole) = &mut made
        {
            // The cursor stays where it was put in the start of the text.
            let at = head.editor.position();
            if (at.line, at.column) != (0, 0) {
                whole.editor.select(at, at);
            }
            whole.editor.set_vim(self.editing.vim);
            self.source = made.take();
            self.loading = false;
            self.put(drawing);
            return Task::none();
        }
        match &mut self.source {
            Some(source) => {
                let own = source.written.as_deref() == Some(&*text);
                if own || text == source.text() {
                    return Task::none();
                }
                if source.unsaved() {
                    // The edits win over a change made elsewhere, which is kept for Revert To.
                    source.kept = false;
                    self.notice = Some(crate::fl!("editor-changed-elsewhere"));
                    return Task::none();
                }
                source.reload(&text);
                // The next save keeps the file as changed elsewhere.
                source.kept = false;
            }
            None if !self.kind.laid_out() => {
                self.source =
                    Some(made.unwrap_or_else(|| source::Source::new(&text, self.editing.vim)));
                focus = operation::focus(self.editor_id.clone());
            }
            None => {}
        }
        self.loading = false;
        let task = self.show_drawing(drawing, true);
        self.resync();
        if self.source.is_none() {
            self.text = text;
        }
        Task::batch([task, focus])
    }

    /// Draws and counts `text` here and now; `reload` loads its pictures again too.
    fn show(&mut self, text: &str, reload: bool) -> Task<Message> {
        self.show_drawing(Drawing::of(text, self.kind, &self.path), reload)
    }

    /// Shows a drawing of the newest text.
    fn show_drawing(&mut self, drawing: Drawing, reload: bool) -> Task<Message> {
        self.put(drawing);
        // A drawing still under way is of an older text.
        self.drawings += 1;
        self.drawn = self
            .source
            .as_ref()
            .map_or(0, |source| source.editor.revision());
        if reload {
            self.images_requested.clear();
        }
        self.request_pictures()
    }

    fn put(&mut self, drawing: Drawing) {
        self.page = drawing.page;
        self.counts = drawing.counts;
        self.error = None;
        self.goal = None;
        self.search();
    }

    /// Counts the matches in the document or, while it shows, the source.
    fn search(&mut self) {
        if self.source_shown {
            if let Some(source) = &mut self.source {
                self.matches = source.matches(&self.query).len();
            }
            return;
        }
        self.found = find::Found::new(&self.page.items, &self.query);
        self.matches = self.found.count;
    }

    /// Loads the pictures the document names that were not asked for yet, one after the other.
    fn request_pictures(&mut self) -> Task<Message> {
        let mut wanted = Vec::new();
        for url in &self.page.pictures {
            if self.images_requested.insert(url.clone())
                && let Some(path) = picture_file(&self.path, url, self.kind)
            {
                wanted.push((url.clone(), path));
            }
        }
        if wanted.is_empty() {
            return Task::none();
        }
        let (sender, pictures) = mpsc::unbounded();
        std::thread::spawn(move || {
            for (url, path) in wanted {
                if sender.unbounded_send((url, load_image(path))).is_err() {
                    break;
                }
            }
        });
        Task::run(pictures, |(url, picture)| {
            Message::ImageLoaded(url, picture)
        })
    }

    /// Brings the document, counts and matches up to the edited text now, and loads its pictures.
    fn catch_up(&mut self) -> Task<Message> {
        let Some(source) = &mut self.source else {
            return Task::none();
        };
        source.behind = false;
        let text = source.text();
        self.show(&text, false)
    }

    /// Draws the edited text away from the editor, unless a drawing is under way or the document shows it.
    fn redraw(&mut self) -> Task<Message> {
        let Some(source) = &self.source else {
            return Task::none();
        };
        let revision = source.editor.revision();
        if self.drawing.is_some() || self.drawn == revision {
            return Task::none();
        }
        self.drawings += 1;
        let drawing = self.drawings;
        self.drawing = Some(drawing);
        let text = source.text();
        let kind = self.kind;
        let path = self.path.clone();
        Task::perform(
            crate::image::editor::spawn(move || Drawing::of(&text, kind, &path)),
            move |document| {
                Message::Drawn(drawing, revision, Once(Arc::new(Mutex::new(document.ok()))))
            },
        )
    }

    /// Takes in a drawing, then redraws if the text changed meanwhile or loads pictures if typing paused.
    fn drawn(&mut self, drawing: u64, revision: u64, document: Option<Drawing>) -> Task<Message> {
        if self.drawing == Some(drawing) {
            self.drawing = None;
        }
        if drawing == self.drawings {
            // A failed drawing leaves the document as it was until the next change.
            if let Some(document) = document {
                self.put(document);
            }
            self.drawn = revision;
            self.resync();
        }
        Task::batch([self.redraw(), self.load_pictures_if_due()])
    }

    /// Loads the document's new pictures once the typing has paused and it shows the newest text.
    fn load_pictures_if_due(&mut self) -> Task<Message> {
        let due = self
            .source
            .as_ref()
            .is_some_and(|source| source.catch_up_due() && self.drawn == source.editor.revision());
        if !due {
            return Task::none();
        }
        if let Some(source) = &mut self.source {
            source.behind = false;
        }
        self.request_pictures()
    }

    /// Handles what an edit or key in the editor did.
    fn edited(&mut self, events: Vec<source_editor::Event>) -> Task<Message> {
        use source_editor::Event;
        let mut tasks = Vec::new();
        let mut changed = false;
        for event in events {
            match event {
                Event::Changed => {
                    changed = true;
                    if let Some(source) = &mut self.source {
                        source.changed();
                    }
                }
                Event::Write => tasks.push(self.save()),
                Event::Close | Event::WriteClose => self.effects.push(Effect::Close),
                Event::Unknown(command) => {
                    if let Some(source) = &mut self.source {
                        source.said = Some(crate::fl!("editor-vim-unknown", command = command));
                    }
                }
                Event::NotFound(text) => {
                    if let Some(source) = &mut self.source {
                        source.said = Some(crate::fl!("editor-vim-not-found", text = text));
                    }
                }
            }
        }
        if changed {
            tasks.push(self.redraw());
        }
        tasks.push(self.schedule());
        Task::batch(tasks)
    }

    /// Starts the timer for the next save or redraw, unless one runs.
    fn schedule(&mut self) -> Task<Message> {
        if self.ticking {
            return Task::none();
        }
        let Some(wait) = self.source.as_ref().and_then(source::Source::wait) else {
            return Task::none();
        };
        self.ticking = true;
        Task::perform(
            crate::image::editor::spawn(move || std::thread::sleep(wait)),
            |_| Message::Tick,
        )
    }

    /// Writes the edited text to the file, if it has changes.
    fn save(&mut self) -> Task<Message> {
        if !self.source.as_ref().is_some_and(source::Source::unsaved) {
            return Task::none();
        }
        let Some((text, revision, keep)) = self.start_save() else {
            return Task::none();
        };
        let Some(writer) = self.source.as_ref().map(|source| source.writer.clone()) else {
            return Task::none();
        };
        let path = self.path.clone();
        Task::perform(
            crate::image::editor::spawn(move || writer.write(&path, &text, revision, keep)),
            move |result| {
                Message::Saved(
                    revision,
                    result.unwrap_or_else(|_| Err(crate::fl!("editor-saving-stopped"))),
                )
            },
        )
    }

    /// Once created, the editor stays with the document even while hidden.
    /// Its lines own the text, so release the original input buffer.
    fn ensure_source(&mut self) {
        if self.source.is_none() {
            let text = std::mem::take(&mut self.text);
            self.source = Some(source::Source::new(&text, self.editing.vim));
        }
    }

    /// Shows or hides the Markdown's source; hiding it saves and draws the edits at once.
    fn toggle_source(&mut self) -> Task<Message> {
        if !self.kind.laid_out() || self.loading {
            return Task::none();
        }
        self.source_shown = !self.source_shown;
        // The search moves between the document and the source.
        self.query.clear();
        self.current = None;
        self.search();
        if self.source_shown {
            self.ensure_source();
            // A caret in the document keeps the keyboard.
            let focus = if self.inline.is_some() {
                Task::none()
            } else {
                operation::focus(self.editor_id.clone())
            };
            return Task::batch([focus, self.load_versions()]);
        }
        let save = self.save();
        Task::batch([save, self.catch_up()])
    }

    fn undo(&mut self, redo: bool) -> Task<Message> {
        let Some(source) = &mut self.source else {
            return Task::none();
        };
        let changed = if redo {
            source.editor.redo()
        } else {
            source.editor.undo()
        };
        if !changed {
            return Task::none();
        }
        source.changed();
        if self.inline.is_some() {
            // The paragraph being edited follows the editor's cursor.
            let markdown = source.text();
            let at = offset_of(&markdown, source.editor.position());
            let task = self.show(&markdown, false);
            self.follow(&markdown, at, None);
            return Task::batch([task, self.schedule()]);
        }
        Task::batch([self.redraw(), self.schedule()])
    }

    /// Scrolls the caret of the paragraph being edited into view, when it is out of it.
    fn show_caret(&self) -> Task<Message> {
        if self.inline.is_none() {
            return Task::none();
        }
        let covered = component::bar_insets(false).0;
        iced::advanced::widget::operate(leaf::ShowCaret::new(self.scroll_id.clone(), covered))
            .map(|y| Message::Reveal(JUMPS, y))
    }

    /// The Markdown as edited, or else as read.
    fn markdown(&self) -> Arc<str> {
        self.source
            .as_ref()
            .map_or_else(|| self.text.clone(), source::Source::text)
    }

    /// The document shows an older text than the editor's.
    fn stale(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| self.drawn != source.editor.revision())
    }

    /// Paragraph `index` of the document shown, or line of code, horizontal rule or picture.
    fn paragraph(&self, markdown: &str, index: usize) -> Option<inline::Leaf> {
        let leaves = inline::leaves(&self.page.items);
        let (text, place) = leaves.get(index)?;
        if let Some(text) = text {
            return Some(inline::Leaf::new(markdown, &text.sources(), *place));
        }
        let alike = |other: &&(Option<&page::Text>, inline::Place)| {
            other.1.whole && other.1.picture == place.picture
        };
        let nth = leaves[..index].iter().filter(alike).count();
        let written = whole_ranges(markdown, place.picture);
        // Where the editor's parse finds others than the drawing has, they can't be told apart.
        if written.len() != leaves.iter().filter(alike).count() {
            return None;
        }
        Some(inline::Leaf::whole(
            written.get(nth)?.clone(),
            place.picture,
        ))
    }

    /// The horizontal rule, or with `picture` the picture, written at Markdown byte `at`, with its place among the
    /// paragraphs.
    fn whole_at(&self, markdown: &str, at: usize, picture: bool) -> Option<(usize, inline::Leaf)> {
        let nth = whole_ranges(markdown, picture)
            .iter()
            .position(|range| range.start == at)?;
        let index = inline::leaves(&self.page.items)
            .iter()
            .enumerate()
            .filter(|(_, (_, place))| place.whole && place.picture == picture)
            .nth(nth)?
            .0;
        Some((index, self.paragraph(markdown, index)?))
    }

    /// The places among the paragraphs of the lines of the code block, or the cells of the table, that holds paragraph
    /// `index`: a drag from outside takes either whole, and one from inside stays in it.
    fn held(&self, markdown: &str, index: usize) -> Option<std::ops::RangeInclusive<usize>> {
        self.block_run(markdown, index, false)
            .or_else(|| self.block_run(markdown, index, true))
    }

    /// The places among the paragraphs of the code block's lines, or with `table` the table's cells, around `index`.
    fn block_run(
        &self,
        markdown: &str,
        index: usize,
        table: bool,
    ) -> Option<std::ops::RangeInclusive<usize>> {
        let leaves = inline::leaves(&self.page.items);
        let start = |index: usize| {
            let (text, place) = leaves.get(index)?;
            if (table && !place.table) || (!table && !place.code) {
                return None;
            }
            text.as_ref()?.range()
        };
        let at = start(index)?.start;
        let block = if table {
            block::table_at(markdown, at)?
        } else {
            block::code_block_at(markdown, at)?
        };
        let within = |index: usize| start(index).is_some_and(|line| block.contains(&line.start));
        let mut first = index;
        while first > 0 && within(first - 1) {
            first -= 1;
        }
        let mut last = index;
        while within(last + 1) {
            last += 1;
        }
        Some(first..=last)
    }

    /// Where a drag that reached paragraph `index` at `offset` ends, if it goes there: a code block or a table is taken
    /// whole from outside it, and a drag from inside one stays in it.
    fn swept(&self, index: usize, offset: usize) -> Option<(usize, usize)> {
        let inline = self.inline.as_ref()?;
        let markdown = self.markdown();
        if let Some(lines) = self.held(&markdown, inline.index) {
            return lines.contains(&index).then_some((index, offset));
        }
        let Some(lines) = self.held(&markdown, index) else {
            return Some((index, offset));
        };
        Some(if index > inline.index {
            let last = *lines.end();
            let length = self
                .paragraph(&markdown, last)
                .map_or(0, |leaf| leaf.text.len());
            (last, length)
        } else {
            (*lines.start(), 0)
        })
    }

    /// Where the rule, code block or table at selection end `index` is written, when it goes whole: a code block or a
    /// table only where the other end, `other`, is outside it.
    fn whole(&self, markdown: &str, index: usize, other: usize) -> Option<std::ops::Range<usize>> {
        let leaf = self.paragraph(markdown, index)?;
        if leaf.place.whole {
            return Some(leaf.bounds(markdown));
        }
        if !(leaf.place.code || leaf.place.table) || self.held(markdown, index)?.contains(&other) {
            return None;
        }
        let at = leaf.bounds(markdown).start;
        if leaf.place.table {
            block::table_at(markdown, at)
        } else {
            block::code_block_at(markdown, at)
        }
    }

    /// What replacing the selection from `first` to `last` in one table with `inserted` changes: the cells keep their
    /// places, emptied of what is selected, and `inserted` goes in the first.
    fn replaced_in_table(
        &self,
        markdown: &str,
        (first, from): (usize, usize),
        (last, to): (usize, usize),
        inserted: &str,
        typing: Option<&inline::Style>,
    ) -> Option<inline::Change> {
        let changes: Vec<inline::Change> = (first..=last)
            .filter_map(|index| {
                let leaf = self.paragraph(markdown, index)?;
                let length = if leaf.text == inline::EMPTY {
                    0
                } else {
                    leaf.text.len()
                };
                let start = if index == first { from.min(length) } else { 0 };
                let end = if index == last {
                    to.min(length)
                } else {
                    length
                };
                let (text, style) = if index == first {
                    (inserted, typing)
                } else {
                    ("", None)
                };
                if start >= end && text.is_empty() {
                    return None;
                }
                leaf.edit(markdown, start..end.max(start), text, style)
            })
            .collect();
        block::combine(markdown, &changes, 0)
    }

    /// Selects the horizontal rule or picture at `index` among the paragraphs, whole.
    fn pick_whole(&mut self, index: usize) -> Task<Message> {
        if !self.editable() {
            return Task::none();
        }
        self.ensure_source();
        let task = if self
            .inline
            .as_ref()
            .is_some_and(|inline| inline.index == index)
        {
            Task::none()
        } else {
            self.enter(index, |_| 0, None)
        };
        if let Some(inline) = &mut self.inline
            && inline.leaf.place.whole
        {
            inline.reach = Some((inline.index, 0));
        }
        task
    }

    /// Checks or unchecks the `nth` of the document's `count` task list items, keeping the caret where it is.
    fn toggle_task(&mut self, nth: usize, count: usize) -> Task<Message> {
        if !self.editable() {
            return Task::none();
        }
        self.ensure_source();
        let markdown = self.markdown();
        let tasks = block::tasks(&markdown);
        let Some((range, done)) = tasks.get(nth).filter(|_| tasks.len() == count).cloned() else {
            return Task::none();
        };
        // The box keeps its length, so the caret's place in the Markdown stays good.
        let (caret, keep) = match &self.inline {
            Some(inline) => (
                inline.leaf.to_source(inline.caret),
                Some((inline.caret, inline.anchor)),
            ),
            None => (range.start, None),
        };
        let text = if done { "[ ]" } else { "[x]" };
        self.apply(
            Some(inline::Change {
                range,
                text: text.to_owned(),
                caret,
                leaf: None,
            }),
            keep,
        )
    }

    /// Makes the empty paragraph being edited a horizontal rule, going on in an empty paragraph after it.
    fn insert_rule(&mut self) -> Task<Message> {
        let markdown = self.markdown();
        let Some(inline) = &mut self.inline else {
            return Task::none();
        };
        let change = inline.leaf.to_rule(&markdown);
        inline.bar = false;
        inline.typing = None;
        self.apply(change, None)
    }

    /// Puts an empty table of three columns and two rows in place of the empty paragraph, with the caret in its
    /// first cell.
    fn insert_table(&mut self) -> Task<Message> {
        let markdown = self.markdown();
        let Some(inline) = &mut self.inline else {
            return Task::none();
        };
        let (written, _) = table::Table::empty(3, 2).write();
        let lines: Vec<&str> = written.lines().collect();
        let change = inline.leaf.to_block(&markdown, &lines, Some(2));
        inline.bar = false;
        inline.typing = None;
        self.apply(change, None)
    }

    /// Asks for a picture file, for a new picture or, with `replace`, for the selected one.
    fn choose_picture(&self, session: u64, replace: bool) -> Task<Message> {
        if !self.in_session(session) {
            return Task::none();
        }
        let folder = self.path.parent().map(Path::to_path_buf);
        Task::perform(crate::dialog::choose_picture(folder), move |chosen| {
            Message::PictureChosen(session, replace, chosen)
        })
    }

    /// Puts the picture at `path` in place of the empty paragraph being edited, going on in an empty paragraph after it.
    fn insert_picture(&mut self, path: &Path) -> Task<Message> {
        let markdown = self.markdown();
        let written = block::Picture {
            description: path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            address: picture_address(&self.path, path),
            title: String::new(),
        }
        .write();
        let Some(inline) = &mut self.inline else {
            return Task::none();
        };
        let change = inline.leaf.to_block(&markdown, &[written.as_str()], None);
        inline.bar = false;
        inline.typing = None;
        self.apply(change, None)
    }

    /// The selected picture as written, and where.
    fn picture_here(&self, markdown: &str) -> Option<(block::Picture, std::ops::Range<usize>)> {
        let inline = self.inline.as_ref()?;
        if !inline.leaf.place.picture {
            return None;
        }
        let range = inline.leaf.bounds(markdown);
        Some((block::Picture::read(markdown, &range)?, range))
    }

    /// What the bar of the selected picture shows.
    fn picture_bar(&self) -> Option<PictureBar> {
        let inline = self.inline.as_ref()?;
        let (picture, _) = self.picture_here(&self.markdown())?;
        Some(PictureBar {
            session: inline.session,
            typing: inline.describing.is_some(),
            description: inline.describing.clone().unwrap_or(picture.description),
            file: local_target(&self.path, &picture.address).is_some_and(|path| path.is_file()),
        })
    }

    /// Writes the selected picture again with `change` made to it, and keeps it selected.
    fn rewrite_picture(&mut self, change: impl FnOnce(&mut block::Picture)) -> Task<Message> {
        let catch_up = self.caught_up();
        let markdown = self.markdown();
        let Some((mut picture, range)) = self.picture_here(&markdown) else {
            return catch_up;
        };
        change(&mut picture);
        let start = range.start;
        let edit = inline::Change {
            range,
            text: picture.write(),
            caret: start,
            leaf: None,
        };
        let Some(markdown) = self.splice(&edit) else {
            return catch_up;
        };
        let shown = self.show(&markdown, false);
        if let Some((index, leaf)) = self.whole_at(&markdown, start, true)
            && let Some(inline) = &mut self.inline
        {
            inline.index = index;
            inline.leaf = leaf;
            inline.caret = 0;
            inline.anchor = None;
            inline.reach = Some((index, 0));
            inline.describing = None;
        }
        Task::batch([catch_up, shown, self.schedule()])
    }

    /// Does what the bar of the selected picture asks.
    fn picture_edit(&mut self, edit: PictureEdit) -> Task<Message> {
        match edit {
            PictureEdit::Describe(typed) => {
                if let Some(inline) = &mut self.inline {
                    inline.describing = Some(typed);
                }
                Task::none()
            }
            PictureEdit::Described => {
                let Some(typed) = self
                    .inline
                    .as_mut()
                    .and_then(|inline| inline.describing.take())
                else {
                    return Task::none();
                };
                self.rewrite_picture(move |picture| picture.description = typed)
            }
            PictureEdit::Open => {
                let file = self
                    .picture_here(&self.markdown())
                    .and_then(|(picture, _)| local_target(&self.path, &picture.address))
                    .filter(|path| path.is_file());
                if let Some(path) = file {
                    self.effects.push(Effect::OpenPath(path));
                }
                Task::none()
            }
        }
    }

    /// Brings the document up to the newest text, for the paragraphs to be found in it.
    fn caught_up(&mut self) -> Task<Message> {
        if self.stale() {
            self.catch_up()
        } else {
            Task::none()
        }
    }

    /// What the bar of the table the caret is in offers there.
    fn table_bar(&self) -> Option<TableBar> {
        let inline = self.inline.as_ref()?;
        let (found, (row, column)) = self.table_here(&self.markdown())?;
        Some(TableBar {
            session: inline.session,
            align: found.aligns.get(column).copied().unwrap_or_default(),
            header: row == 0,
        })
    }

    /// The table the caret is in, and its cell there.
    fn table_here(&self, markdown: &str) -> Option<(table::Table, table::Spot)> {
        let inline = self.inline.as_ref()?;
        if !inline.leaf.place.table {
            return None;
        }
        let at = inline.leaf.to_source(inline.caret);
        let found = table::Table::find(markdown, at)?;
        let spot = found.spot(at)?;
        Some((found, spot))
    }

    /// Changes the table the caret is in.
    fn edit_table(&mut self, edit: table::Edit) -> Task<Message> {
        let catch_up = self.caught_up();
        let markdown = self.markdown();
        let Some((found, spot)) = self.table_here(&markdown) else {
            return catch_up;
        };
        let change = found.edit(&markdown, edit, spot);
        if let Some(inline) = &mut self.inline {
            inline.bar = false;
            inline.typing = None;
        }
        Task::batch([catch_up, self.apply(change, None)])
    }

    /// Edits cell `spot` of table `found` next, with the caret at the end of its text.
    fn go_to_cell(
        &mut self,
        markdown: &str,
        found: &table::Table,
        spot: table::Spot,
        arrive: Option<leaf::Arrive>,
    ) -> Task<Message> {
        // A row that leaves cells out has no paragraphs for them, until it's written out whole.
        if found.ragged {
            return self.apply(Some(found.rewrite(spot)), None);
        }
        let Some(cell) = found.cells.get(spot.0).and_then(|row| row.get(spot.1)) else {
            return Task::none();
        };
        let Some((index, _)) = self.locate(markdown, cell.end) else {
            return Task::none();
        };
        self.enter(index, |leaf| leaf.text.len(), arrive)
    }

    /// Tab goes on to the next cell, adding a row after the last, and Shift+Tab back to the one before.
    fn tab(&mut self, back: bool) -> Task<Message> {
        let catch_up = self.caught_up();
        let markdown = self.markdown();
        let Some((found, (row, column))) = self.table_here(&markdown) else {
            return catch_up;
        };
        let last = found.columns().saturating_sub(1);
        let to = if back {
            match (row, column) {
                (0, 0) => return catch_up,
                (row, 0) => (row - 1, last),
                (row, column) => (row, column - 1),
            }
        } else if column < last {
            (row, column + 1)
        } else if row + 1 < found.rows.len() {
            (row + 1, 0)
        } else {
            return Task::batch([catch_up, self.apply(Some(found.add_row(0)), None)]);
        };
        Task::batch([catch_up, self.go_to_cell(&markdown, &found, to, None)])
    }

    /// Enter in a table goes down to the cell below, adding a row under the last.
    fn table_enter(&mut self) -> Task<Message> {
        let catch_up = self.caught_up();
        let markdown = self.markdown();
        let Some((found, (row, column))) = self.table_here(&markdown) else {
            return catch_up;
        };
        if row + 1 < found.rows.len() {
            return Task::batch([
                catch_up,
                self.go_to_cell(&markdown, &found, (row + 1, column), None),
            ]);
        }
        Task::batch([catch_up, self.apply(Some(found.add_row(column)), None)])
    }

    /// Up and Down in a table go along the column, and past its first or last row out of the table.
    fn table_leave(&mut self, up: bool, left: f32) -> Task<Message> {
        use leaf::Arrive;
        let catch_up = self.caught_up();
        let markdown = self.markdown();
        let Some((found, (row, column))) = self.table_here(&markdown) else {
            return catch_up;
        };
        let arrive = if up {
            Arrive::Bottom(left)
        } else {
            Arrive::Top(left)
        };
        let to = if up {
            row.checked_sub(1)
        } else {
            Some(row + 1).filter(|below| *below < found.rows.len())
        };
        if let Some(to) = to {
            return Task::batch([
                catch_up,
                self.go_to_cell(&markdown, &found, (to, column), Some(arrive)),
            ]);
        }
        let Some(index) = self.inline.as_ref().map(|inline| inline.index) else {
            return catch_up;
        };
        let leaves = inline::leaves(&self.page.items);
        let inside = |at: &usize| {
            leaves.get(*at).is_some_and(|(text, place)| {
                place.table
                    && text
                        .and_then(page::Text::range)
                        .is_some_and(|range| found.range.contains(&range.start))
            })
        };
        let text = |at: &usize| {
            leaves
                .get(*at)
                .is_some_and(|(text, _)| text.is_some_and(|text| text.range().is_some()))
        };
        let next = if up {
            let first = (0..=index).rev().take_while(inside).last().unwrap_or(index);
            (0..first).rev().find(text)
        } else {
            let last = (index..leaves.len())
                .take_while(inside)
                .last()
                .unwrap_or(index);
            (last + 1..leaves.len()).find(text)
        };
        let task = match next {
            Some(next) => self.enter(
                next,
                |leaf| if up { leaf.text.len() } else { 0 },
                Some(arrive),
            ),
            // Below a table that ends the document, an empty paragraph is made for the caret.
            None if !up => self.apply(Some(found.paragraph_after()), None),
            None => Task::none(),
        };
        Task::batch([catch_up, task])
    }

    /// The paragraph that holds Markdown byte `at`, or else the one after it.
    fn locate(&self, markdown: &str, at: usize) -> Option<(usize, inline::Leaf)> {
        let leaves: Vec<_> = inline::leaves(&self.page.items)
            .into_iter()
            .enumerate()
            .filter_map(|(index, (text, place))| {
                let text = text?;
                Some((index, text, place, text.range()?))
            })
            .collect();
        let mut chosen = leaves
            .iter()
            .rposition(|(.., range)| range.start <= at)
            .unwrap_or(0);
        if let Some((.., range)) = leaves.get(chosen)
            && chosen + 1 < leaves.len()
            && range.end < at
            && markdown
                .get(range.end..at)
                .is_some_and(|between| between.contains('\n'))
        {
            chosen += 1;
        }
        let (index, text, place, _) = leaves.get(chosen)?;
        Some((*index, inline::Leaf::new(markdown, &text.sources(), *place)))
    }

    /// Makes `change` in the editor, returning the Markdown after it.
    fn splice(&mut self, change: &inline::Change) -> Option<Arc<str>> {
        let source = self.source.as_mut()?;
        let markdown = source.text();
        if change.range.end > markdown.len() {
            return None;
        }
        let start = position_of(&markdown, change.range.start);
        let end = position_of(&markdown, change.range.end);
        source.editor.replace(start, end, &change.text);
        source.changed();
        Some(source.text())
    }

    /// Makes an edit of the paragraph being edited, keeping the caret and selection at `keep` if given.
    fn apply(
        &mut self,
        change: Option<inline::Change>,
        keep: Option<(usize, Option<usize>)>,
    ) -> Task<Message> {
        let Some(change) = change else {
            return Task::none();
        };
        let Some(markdown) = self.splice(&change) else {
            return Task::none();
        };
        let mut tasks = Vec::new();
        match change.leaf {
            Some(leaf) => {
                if let Some(inline) = &mut self.inline {
                    inline.caret = leaf.to_shown(change.caret);
                    inline.anchor = None;
                    inline.leaf = leaf;
                }
                tasks.push(self.redraw());
            }
            // The paragraphs changed, so the document is drawn again now.
            None => {
                tasks.push(self.show(&markdown, false));
                self.follow(&markdown, change.caret, keep);
            }
        }
        tasks.push(self.schedule());
        Task::batch(tasks)
    }

    /// Moves editing to the paragraph holding Markdown byte `at`, with the caret there or at `keep`.
    fn follow(&mut self, markdown: &str, at: usize, keep: Option<(usize, Option<usize>)>) {
        let Some((index, mut leaf)) = self.locate(markdown, at) else {
            self.inline = None;
            return;
        };
        leaf.extend_to(markdown, at);
        let Some(inline) = &mut self.inline else {
            return;
        };
        let length = leaf.text.len();
        let (caret, anchor) = keep.unwrap_or((leaf.to_shown(at), None));
        inline.caret = caret.min(length);
        inline.anchor = anchor.map(|anchor| anchor.min(length));
        inline.index = index;
        inline.leaf = leaf;
    }

    /// Takes the paragraph being edited from a new drawing of the newest text.
    fn resync(&mut self) {
        if self.stale() {
            return;
        }
        let Some(inline) = &self.inline else {
            return;
        };
        let markdown = self.markdown();
        let at = inline.leaf.to_source(inline.caret);
        match self
            .paragraph(&markdown, inline.index)
            .filter(|leaf| leaf.text == inline.leaf.text)
        {
            Some(leaf) => {
                if let Some(inline) = &mut self.inline {
                    inline.leaf = leaf;
                }
            }
            None => self.follow(&markdown, at, None),
        }
    }

    /// Starts editing paragraph `index` of the document where it was pressed.
    fn press(&mut self, index: usize, offset: usize) -> Task<Message> {
        if !self.editable()
            || self
                .inline
                .as_ref()
                .is_some_and(|inline| inline.index == index)
        {
            return Task::none();
        }
        self.ensure_source();
        self.enter(index, |leaf| offset.min(leaf.text.len()), None)
    }

    /// Edits paragraph `index` next, after taking out the empty paragraph the last one may have left.
    fn enter(
        &mut self,
        index: usize,
        caret: impl FnOnce(&inline::Leaf) -> usize,
        arrive: Option<leaf::Arrive>,
    ) -> Task<Message> {
        self.escaped = false;
        let mut tasks = Vec::new();
        if self.stale() {
            tasks.push(self.catch_up());
        }
        let markdown = self.markdown();
        let Some(mut leaf) = self.paragraph(&markdown, index) else {
            return Task::batch(tasks);
        };
        let mut index = index;
        let mut caret = caret(&leaf);
        let left = self.inline.take();
        if let Some(removal) = left.and_then(|left| left.leaf.remove_empty(&markdown))
            && let Some(markdown) = self.splice(&removal)
        {
            let mut at = leaf.to_source(caret);
            if removal.range.end <= at {
                at -= removal.range.len() - removal.text.len();
            }
            tasks.push(self.show(&markdown, false));
            tasks.push(self.schedule());
            let found = if leaf.place.whole {
                self.whole_at(&markdown, at, leaf.place.picture)
            } else {
                self.locate(&markdown, at)
            };
            let Some(found) = found else {
                return Task::batch(tasks);
            };
            (index, leaf) = found;
            caret = leaf.to_shown(at);
        }
        self.sessions += 1;
        self.inline = Some(Inline {
            index,
            leaf,
            caret,
            anchor: None,
            arrive,
            session: self.sessions,
            typing: None,
            reach: None,
            dragging: false,
            linking: None,
            describing: None,
            bar: false,
        });
        Task::batch(tasks)
    }

    /// Ends editing in the document, taking out the empty paragraph Enter may have left.
    fn stop_inline(&mut self) -> Task<Message> {
        let Some(left) = self.inline.take() else {
            return Task::none();
        };
        let markdown = self.markdown();
        let Some(removal) = left.leaf.remove_empty(&markdown) else {
            return Task::none();
        };
        match self.splice(&removal) {
            Some(markdown) => Task::batch([self.show(&markdown, false), self.schedule()]),
            None => Task::none(),
        }
    }

    /// Goes on to the paragraph above or below, or before or after, the one being edited.
    fn leave(&mut self, leave: leaf::Leave) -> Task<Message> {
        use leaf::{Arrive, Leave};
        let Some(inline) = &mut self.inline else {
            return Task::none();
        };
        if inline.leaf.place.table
            && let Leave::Up(left) | Leave::Down(left) = leave
        {
            return self.table_leave(matches!(leave, Leave::Up(_)), left);
        }
        let forward = matches!(leave, Leave::Down(_) | Leave::Forward);
        let leaves = inline::leaves(&self.page.items);
        // The caret passes over horizontal rules, and text it can't edit.
        let text = |index: &usize| {
            leaves
                .get(*index)
                .is_some_and(|(text, _)| text.is_some_and(|text| text.range().is_some()))
        };
        let next = if forward {
            (inline.index + 1..leaves.len()).find(text)
        } else {
            (0..inline.index).rev().find(text)
        };
        let Some(next) = next else {
            if inline.leaf.place.whole {
                return Task::none();
            }
            inline.caret = if forward { inline.leaf.text.len() } else { 0 };
            inline.anchor = None;
            return Task::none();
        };
        let arrive = match leave {
            Leave::Up(left) => Some(Arrive::Bottom(left)),
            Leave::Down(left) => Some(Arrive::Top(left)),
            Leave::Back | Leave::Forward => None,
        };
        self.enter(
            next,
            |leaf| if forward { 0 } else { leaf.text.len() },
            arrive,
        )
    }

    /// Does what the paragraph being edited asks for.
    fn inline_edit(&mut self, edit: leaf::Edit) -> Task<Message> {
        use leaf::Edit;
        let markdown = self.markdown();
        let Some(inline) = &mut self.inline else {
            return Task::none();
        };
        if !matches!(edit, Edit::Link) {
            inline.linking = None;
        }
        if !matches!(
            edit,
            Edit::Style(_) | Edit::Plain | Edit::Bar | Edit::Drag(_)
        ) {
            inline.bar = false;
        }
        if inline.reach.is_some() {
            match edit {
                Edit::Insert(typed) => return self.replace_across(&typed),
                Edit::Delete(_) | Edit::Join { .. } => return self.replace_across(""),
                Edit::Split { hard } => {
                    // The selection goes, then the paragraph breaks where it was.
                    let session = inline.session;
                    return Task::batch([
                        self.replace_across(""),
                        Task::done(Message::Inline(session, Edit::Split { hard })),
                    ]);
                }
                Edit::Style(toggle) => return self.restyle_across(Restyle::Toggle(toggle)),
                Edit::Plain => return self.restyle_across(Restyle::Plain),
                Edit::Copy { cut } => return self.copy_across(cut),
                Edit::Collapse { forward } => {
                    let Some((start, end)) = inline.ends() else {
                        return Task::none();
                    };
                    let (index, offset) = if forward { end } else { start };
                    inline.reach = None;
                    inline.anchor = None;
                    if index == inline.index {
                        inline.caret = offset.min(inline.leaf.text.len());
                        return Task::none();
                    }
                    return self.enter(index, |leaf| offset.min(leaf.text.len()), None);
                }
                _ => {}
            }
        }
        match edit {
            Edit::Select { caret, anchor } => {
                inline.caret = caret.min(inline.leaf.text.len());
                inline.anchor = anchor.filter(|anchor| *anchor != caret);
                inline.arrive = None;
                inline.typing = None;
                inline.reach = None;
                Task::none()
            }
            Edit::Past {
                caret,
                anchor,
                down,
            } => {
                inline.caret = caret.min(inline.leaf.text.len());
                inline.anchor = anchor.filter(|anchor| *anchor != caret);
                inline.arrive = None;
                inline.typing = None;
                // Past the other side, the paragraph that was reached into no longer is.
                if inline
                    .reach
                    .is_some_and(|(other, _)| (other > inline.index) != down)
                {
                    inline.reach = None;
                }
                Task::none()
            }
            Edit::Drag(dragging) => {
                inline.dragging = dragging;
                Task::none()
            }
            Edit::Bar => {
                inline.bar = true;
                inline.anchor = None;
                Task::none()
            }
            Edit::Copy { .. } | Edit::Collapse { .. } => Task::none(),
            // A style picked with nothing selected stays on for the typing, until the caret is moved.
            Edit::Insert(typed) => {
                let change = inline.leaf.edit(
                    &markdown,
                    inline.selection(),
                    &typed,
                    inline.typing.as_ref(),
                );
                self.apply(change, None)
            }
            Edit::Delete(range) => {
                let change = inline.leaf.edit(&markdown, range, "", None);
                self.apply(change, None)
            }
            Edit::Split { .. } if inline.leaf.place.table => self.table_enter(),
            Edit::Split { hard } => {
                let change = inline.leaf.split(&markdown, inline.caret, hard);
                self.apply(change, None)
            }
            Edit::Join { forward } => {
                // The paragraph after is read from the document, which must show the newest text.
                let catch_up = if self.stale() {
                    self.catch_up()
                } else {
                    Task::none()
                };
                let Some(inline) = &self.inline else {
                    return catch_up;
                };
                let other = if forward {
                    inline.index.checked_add(1)
                } else {
                    inline.index.checked_sub(1)
                };
                // Backspace after a horizontal rule, or Delete before one, selects it, for the next to take out.
                if let Some(other) = other
                    && self
                        .paragraph(&markdown, other)
                        .is_some_and(|leaf| leaf.place.whole)
                {
                    return Task::batch([catch_up, self.pick_whole(other)]);
                }
                let Some(inline) = &self.inline else {
                    return catch_up;
                };
                let empty = inline.leaf.text == inline::EMPTY;
                let change = other
                    .and_then(|other| self.paragraph(&markdown, other))
                    .and_then(|other| {
                        if forward {
                            inline.leaf.join(&markdown, &other)
                        } else {
                            other.join(&markdown, &inline.leaf)
                        }
                    });
                // An empty paragraph that can't be joined is taken out on the way to the next one.
                if change.is_none() && empty {
                    let leave = if forward {
                        leaf::Leave::Forward
                    } else {
                        leaf::Leave::Back
                    };
                    return Task::batch([catch_up, self.leave(leave)]);
                }
                Task::batch([catch_up, self.apply(change, None)])
            }
            Edit::Style(toggle) => {
                let range = inline.selection();
                if range.is_empty() {
                    let style = inline
                        .typing
                        .clone()
                        .unwrap_or_else(|| inline.leaf.style_at(inline.caret));
                    inline.typing = Some(toggle.flipped(&style));
                    return Task::none();
                }
                let keep = (inline.caret, inline.anchor);
                let change = inline.leaf.restyle(&markdown, range, toggle);
                self.apply(change, Some(keep))
            }
            Edit::Plain => {
                let range = inline.selection();
                if range.is_empty() {
                    let style = inline
                        .typing
                        .clone()
                        .unwrap_or_else(|| inline.leaf.style_at(inline.caret));
                    inline.typing = Some(style.plain());
                    return Task::none();
                }
                let keep = (inline.caret, inline.anchor);
                let change = inline.leaf.plain(&markdown, range);
                self.apply(change, Some(keep))
            }
            Edit::Link => self.open_link(),
            Edit::Leave(leave) => self.leave(leave),
            Edit::Tab { back } => self.tab(back),
            Edit::Exit => {
                self.escaped = self.source_shown;
                self.stop_inline()
            }
        }
    }

    /// Replaces a selection that reaches into other paragraphs with `inserted`, joining what is left of its first and last.
    fn replace_across(&mut self, inserted: &str) -> Task<Message> {
        let catch_up = if self.stale() {
            self.catch_up()
        } else {
            Task::none()
        };
        let markdown = self.markdown();
        let Some(inline) = &mut self.inline else {
            return catch_up;
        };
        let Some(((first, from), (last, to))) = inline.ends() else {
            return catch_up;
        };
        let typing = inline.typing.take();
        inline.reach = None;
        inline.anchor = None;
        let change = self.replaced(
            &markdown,
            (first, from),
            (last, to),
            inserted,
            typing.as_ref(),
        );
        Task::batch([catch_up, self.apply(change, None)])
    }

    /// What replacing the selection from `first` to `last`, each a paragraph's place and a shown byte in it, with
    /// `inserted` changes. A rule or a code block at either end goes whole, and what is left of the paragraph past it
    /// stays as it is.
    fn replaced(
        &self,
        markdown: &str,
        (first, from): (usize, usize),
        (last, to): (usize, usize),
        inserted: &str,
        typing: Option<&inline::Style>,
    ) -> Option<inline::Change> {
        let start = self.paragraph(markdown, first)?;
        let end = self.paragraph(markdown, last)?;
        let text = |index: &usize| {
            self.paragraph(markdown, *index)
                .filter(|leaf| !leaf.place.whole && !leaf.place.code)
        };
        match (
            self.whole(markdown, first, last),
            self.whole(markdown, last, first),
        ) {
            (None, None) if start.place.table => {
                self.replaced_in_table(markdown, (first, from), (last, to), inserted, typing)
            }
            (None, None) => start.edit_through(markdown, from, &end, to, inserted, typing),
            (Some(head), Some(_)) if first == last && start.place.picture => {
                block::replace_picture(markdown, head, inserted)
            }
            (Some(head), Some(tail)) => {
                block::replace_lines(markdown, head.start..tail.end, inserted)
            }
            (Some(head), None) => {
                let (next, after) = (first + 1..=last)
                    .filter_map(|index| Some((index, text(&index)?)))
                    .find(|(_, leaf)| leaf.bounds(markdown).start >= head.end)?;
                let typed = if next == last {
                    end.edit(markdown, 0..to, inserted, typing)?
                } else {
                    after.edit_through(markdown, 0, &end, to, inserted, typing)?
                };
                let gone = block::replace_lines(
                    markdown,
                    head.start..block::line_start(markdown, after.bounds(markdown).start),
                    "",
                )?;
                block::combine(markdown, &[gone, typed], 1)
            }
            (None, Some(tail)) => {
                let (before, kept) = (first..last)
                    .rev()
                    .filter_map(|index| Some((index, text(&index)?)))
                    .find(|(_, leaf)| leaf.bounds(markdown).end <= tail.start)?;
                let typed = if before == first {
                    start.edit(markdown, from..start.text.len(), inserted, typing)?
                } else {
                    start.edit_through(markdown, from, &kept, kept.text.len(), inserted, typing)?
                };
                let after = block::line_end(markdown, kept.bounds(markdown).end) + 1;
                let gone = block::replace_lines(markdown, after.min(tail.start)..tail.end, "")?;
                block::combine(markdown, &[typed, gone], 0)
            }
        }
    }

    /// The paragraphs a selection that reaches into other paragraphs restyles, with the part of each it takes in.
    fn restyled_parts(&self, markdown: &str) -> Vec<(inline::Leaf, std::ops::Range<usize>)> {
        let Some(inline) = &self.inline else {
            return Vec::new();
        };
        let Some(((first, _), (last, _))) = inline.ends() else {
            return Vec::new();
        };
        (first..=last)
            .filter_map(|index| {
                let leaf = self.paragraph(markdown, index)?;
                let (range, _) = inline.part(index, leaf.text.len())?;
                (!range.is_empty() && !leaf.place.code).then_some((leaf, range))
            })
            .collect()
    }

    /// Whether `session` is the editing under way, so what it asks for is still meant.
    fn in_session(&self, session: u64) -> bool {
        self.inline
            .as_ref()
            .is_some_and(|inline| inline.session == session)
    }

    /// The first and last paragraphs the selection takes in, as `inline::leaves` lists them.
    fn selected(&self) -> Option<(usize, usize)> {
        let inline = self.inline.as_ref()?;
        Some(match inline.ends() {
            Some(((first, _), (last, _))) => (first, last),
            None => (inline.index, inline.index),
        })
    }

    /// The parts of the selection a style or link changes, each paragraph's with the part it takes in.
    fn style_parts(&self, markdown: &str) -> Vec<(inline::Leaf, std::ops::Range<usize>)> {
        let Some(inline) = &self.inline else {
            return Vec::new();
        };
        if inline.reach.is_some() {
            self.restyled_parts(markdown)
        } else if inline.leaf.place.code || inline.selection().is_empty() {
            Vec::new()
        } else {
            vec![(inline.leaf.clone(), inline.selection())]
        }
    }

    /// What the format bar shows for the selection, while there is one and the pointer has let go.
    fn formats(&self) -> Option<Formats> {
        let inline = self.inline.as_ref()?;
        let markdown = self.markdown();
        if inline.bar && inline.reach.is_none() && inline.leaf.is_empty() && !inline.leaf.place.code
        {
            // Nothing is selected, so the styles are those typing takes next.
            let typing = inline.typing.clone().unwrap_or_default();
            return Some(Formats {
                styles: Some(inline::Toggle::ALL.map(|toggle| toggle.get(&typing))),
                link: None,
                kinds: block::kinds(&self.page.items)
                    .get(inline.index)
                    .copied()
                    .into_iter()
                    .collect(),
                linking: None,
                rule: inline.leaf.to_rule(&markdown).is_some(),
            });
        }
        if inline.dragging || (inline.reach.is_none() && inline.selection().is_empty()) {
            return None;
        }
        let parts = self.style_parts(&markdown);
        let restylable = !parts.is_empty()
            && parts.iter().all(|(leaf, range)| {
                leaf.styled(&markdown, range.clone(), inline::Toggle::Strong)
                    .is_some()
            });
        let styles = restylable.then(|| {
            inline::Toggle::ALL.map(|toggle| {
                parts.iter().all(|(leaf, range)| {
                    leaf.styled(&markdown, range.clone(), toggle) == Some(true)
                })
            })
        });
        // One address for all of it, or none yet.
        let link = restylable.then(|| {
            let mut links = parts
                .iter()
                .map(|(leaf, range)| leaf.link_of(&markdown, range.clone()));
            let first = links.next().flatten();
            first.filter(|first| links.all(|link| link.as_ref() == Some(first)))
        });
        let (first, last) = self.selected()?;
        let kinds = block::kinds(&self.page.items)
            .get(first..=last)
            .map(<[block::Kind]>::to_vec)
            .unwrap_or_default();
        let blocks = BLOCKS
            .iter()
            .any(|(format, ..)| block::allowed(&kinds, *format));
        if styles.is_none() && !blocks {
            return None;
        }
        Some(Formats {
            styles,
            link,
            kinds,
            linking: inline.linking.clone(),
            rule: false,
        })
    }

    /// Makes the paragraphs the selection takes in `format`, or takes it off if all of them are.
    fn reformat(&mut self, format: block::Format) -> Task<Message> {
        let catch_up = if self.stale() {
            self.catch_up()
        } else {
            Task::none()
        };
        let markdown = self.markdown();
        let Some((first, last)) = self.selected() else {
            return catch_up;
        };
        let kinds = block::kinds(&self.page.items);
        let parts: Option<Vec<block::Part>> = (first..=last)
            .map(|index| {
                let leaf = self.paragraph(&markdown, index)?;
                Some(block::Part {
                    bounds: leaf.bounds(&markdown),
                    kind: *kinds.get(index)?,
                    text: leaf.text,
                })
            })
            .collect();
        let Some(parts) = parts else {
            return catch_up;
        };
        let kinds: Vec<block::Kind> = parts.iter().map(|part| part.kind).collect();
        if !block::allowed(&kinds, format) {
            return catch_up;
        }
        let on = !block::all(&kinds, format);
        // Rules, and code blocks selected with text, stay as they are between the runs of paragraphs changed.
        let runs: Vec<&[block::Part]> = parts
            .split(|part| block::passes(part.kind, format))
            .filter(|run| !run.is_empty())
            .collect();
        let mut changed = markdown.to_string();
        let mut caret = None;
        for run in runs.iter().rev() {
            let Some(change) = block::change(&changed, run, format, on) else {
                continue;
            };
            let length = changed.len();
            changed.replace_range(change.range.clone(), &change.text);
            caret = Some(caret.map_or(change.caret, |caret: usize| caret + changed.len() - length));
        }
        let Some(change) = caret.and_then(|caret| block::diff(&markdown, &changed, caret)) else {
            return catch_up;
        };
        let count = inline::leaves(&self.page.items).len();
        let Some(markdown) = self.splice(&change) else {
            return catch_up;
        };
        let show = self.show(&markdown, false);
        // With no paragraph come or gone, each shows the text it did, so the selection stays on it.
        let kept = self.inline.as_ref().and_then(|inline| {
            let leaf = self.paragraph(&markdown, inline.index)?;
            (inline::leaves(&self.page.items).len() == count && leaf.text == inline.leaf.text)
                .then_some(leaf)
        });
        match kept {
            Some(leaf) => {
                if let Some(inline) = &mut self.inline {
                    inline.leaf = leaf;
                }
            }
            None => {
                if let Some(inline) = &mut self.inline {
                    inline.reach = None;
                    inline.anchor = None;
                }
                self.follow(&markdown, change.caret, None);
            }
        }
        Task::batch([catch_up, show, self.schedule()])
    }

    /// Opens the format bar's field for the selection's link, with the address it has.
    fn open_link(&mut self) -> Task<Message> {
        let Some(link) = self.formats().and_then(|formats| formats.link) else {
            return Task::none();
        };
        let Some(inline) = &mut self.inline else {
            return Task::none();
        };
        inline.linking = Some(link.unwrap_or_default());
        Task::batch([
            operation::focus(self.link_id.clone()),
            operation::select_all(self.link_id.clone()),
        ])
    }

    /// Does what the format bar's link field asks.
    fn link_edit(&mut self, edit: LinkEdit) -> Task<Message> {
        let markdown = self.markdown();
        let Some(inline) = &mut self.inline else {
            return Task::none();
        };
        if let LinkEdit::Typed(address) = edit {
            inline.linking = Some(address);
            return Task::none();
        }
        let typed = inline.linking.take().unwrap_or_default();
        // A new editing session gives the paragraph the keys back from the field.
        self.sessions += 1;
        inline.session = self.sessions;
        inline.arrive = None;
        let address = typed.trim();
        let link = match edit {
            LinkEdit::Apply if !address.is_empty() => Some(address.to_owned()),
            LinkEdit::Apply | LinkEdit::Remove => None,
            LinkEdit::Typed(_) | LinkEdit::Cancel => return Task::none(),
        };
        if inline.reach.is_some() {
            return self.restyle_across(Restyle::Link(link));
        }
        let keep = (inline.caret, inline.anchor);
        let change = inline
            .leaf
            .relink(&markdown, inline.selection(), link.as_deref());
        self.apply(change, Some(keep))
    }

    /// Restyles a selection that reaches into other paragraphs: a style goes on, or off if all of it has it.
    fn restyle_across(&mut self, restyle: Restyle) -> Task<Message> {
        let catch_up = if self.stale() {
            self.catch_up()
        } else {
            Task::none()
        };
        let markdown = self.markdown();
        let Some(index) = self.inline.as_ref().map(|inline| inline.index) else {
            return catch_up;
        };
        let parts = self.restyled_parts(&markdown);
        let changes: Vec<_> = match restyle {
            Restyle::Toggle(toggle) => {
                let all = parts.iter().all(|(leaf, range)| {
                    leaf.styled(&markdown, range.clone(), toggle) == Some(true)
                });
                parts
                    .iter()
                    .filter_map(|(leaf, range)| {
                        leaf.restyle_as(&markdown, range.clone(), toggle, !all)
                    })
                    .collect()
            }
            Restyle::Plain => parts
                .iter()
                .filter_map(|(leaf, range)| leaf.plain(&markdown, range.clone()))
                .collect(),
            Restyle::Link(link) => parts
                .iter()
                .filter_map(|(leaf, range)| leaf.relink(&markdown, range.clone(), link.as_deref()))
                .collect(),
        };
        // One change from the first paragraph's to the last's, so one undo takes it back.
        let (Some(start), Some(end)) = (
            changes.first().map(|change| change.range.start),
            changes.last().map(|change| change.range.end),
        ) else {
            return catch_up;
        };
        let mut written = String::new();
        let mut at = start;
        for change in &changes {
            written.push_str(&markdown[at..change.range.start]);
            written.push_str(&change.text);
            at = change.range.end;
        }
        let change = inline::Change {
            range: start..end,
            text: written,
            caret: start,
            leaf: None,
        };
        let Some(markdown) = self.splice(&change) else {
            return catch_up;
        };
        // Only marks changed, so the paragraphs and their shown text, and the selection in them, stay.
        let show = self.show(&markdown, false);
        if let Some(leaf) = self.paragraph(&markdown, index)
            && let Some(inline) = &mut self.inline
        {
            inline.leaf = leaf;
        }
        Task::batch([catch_up, show, self.schedule()])
    }

    /// Copies, or with `cut` cuts, a selection that reaches into other paragraphs, each on a line of its own, but for
    /// the cells of a table's row, which go on one line with tabs between them.
    fn copy_across(&mut self, cut: bool) -> Task<Message> {
        let markdown = self.markdown();
        let Some(inline) = &self.inline else {
            return Task::none();
        };
        let Some(((first, _), (last, _))) = inline.ends() else {
            return Task::none();
        };
        let leaves = inline::leaves(&self.page.items);
        // Each part with the line a table cell is written on.
        let parts: Vec<(String, Option<usize>)> = (first..=last)
            .filter_map(|index| {
                let (text, place) = leaves.get(index)?;
                let Some(text) = text else {
                    return inline.part(index, 0).map(|_| ("---".to_owned(), None));
                };
                let leaf = inline::Leaf::new(&markdown, &text.sources(), *place);
                let shown = if leaf.text == inline::EMPTY {
                    ""
                } else {
                    leaf.text.as_str()
                };
                let (range, _) = inline.part(index, shown.len())?;
                let row = place
                    .table
                    .then(|| block::line_start(&markdown, leaf.bounds(&markdown).start));
                Some((shown.get(range).unwrap_or_default().to_owned(), row))
            })
            .collect();
        let mut copied = String::new();
        for (at, (part, row)) in parts.iter().enumerate() {
            if at > 0 {
                let same_row = row.is_some() && *row == parts[at - 1].1;
                copied.push(if same_row { '\t' } else { '\n' });
            }
            copied.push_str(part);
        }
        let copy = iced::clipboard::write(copied);
        if cut {
            Task::batch([copy, self.replace_across("")])
        } else {
            copy
        }
    }

    /// Lists the versions kept, while the inspector shows them.
    fn load_versions(&self) -> Task<Message> {
        if !self.inspector || self.source.is_none() {
            return Task::none();
        }
        let path = self.path.clone();
        Task::perform(
            crate::image::editor::spawn(move || {
                VersionStore::default_location()
                    .map(|store| store.list(&path))
                    .unwrap_or_default()
            }),
            |versions| Message::Versions(versions.unwrap_or_default()),
        )
    }

    /// Puts back `version` of the file, after saving the edits, which are kept as a version too.
    fn revert(&mut self, version: Version) -> Task<Message> {
        let Some(source) = &mut self.source else {
            return Task::none();
        };
        let path = self.path.clone();
        let revision = source.editor.revision();
        let unsaved = source.unsaved().then(|| source.text());
        let keep = !source.kept;
        let writer = source.writer.clone();
        Task::perform(
            crate::image::editor::spawn(move || {
                writer.restoring(revision, || {
                    if let Some(text) = unsaved {
                        source::write_text(&path, &text, keep)?;
                    }
                    let store = VersionStore::default_location()
                        .ok_or_else(|| crate::fl!("editor-no-versions"))?;
                    let failed = |error: std::io::Error| {
                        crate::fl!("editor-revert-failed", error = error.to_string())
                    };
                    store.restore(&path, &version).map_err(failed)?;
                    std::fs::read_to_string(&path).map_err(failed)
                })
            }),
            |result| {
                Message::Reverted(
                    result.unwrap_or_else(|_| Err(crate::fl!("editor-reverting-stopped"))),
                )
            },
        )
    }

    /// Scrolls the current match into view, once the document is laid out
    /// with it marked.
    fn reveal(&mut self) -> Task<Message> {
        self.goal = None;
        if self.source_shown && !self.kind.laid_out() {
            return Task::none();
        }
        self.jump(0)
    }

    /// Scrolls to a leaf of the document.
    fn go_to(&mut self, leaf: usize) -> Task<Message> {
        self.goal = Some(leaf);
        self.jump(0)
    }

    fn jump(&self, jumps: u8) -> Task<Message> {
        if self.current.is_none() && self.goal.is_none() {
            return Task::none();
        }
        let covered = component::bar_insets(false).0;
        let mut reveal = find::Reveal::new(self.scroll_id.clone(), covered);
        if self.goal.is_some() {
            reveal = reveal.at_top();
        }
        iced::advanced::widget::operate(reveal).map(move |y| Message::Reveal(jumps, y))
    }

    /// A field let go of the keyboard on Escape; the editor takes it back while it shows.
    pub fn escape_taken(&mut self) -> Task<Message> {
        if std::mem::take(&mut self.escaped) {
            return Task::none();
        }
        if self.source_shown {
            operation::focus(self.editor_id.clone())
        } else {
            Task::none()
        }
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if action == Action::Escape && self.overflow_open {
            return Some(self.update(Message::Overflow(false)));
        }
        if self.inline.is_some() && matches!(action, Action::Undo | Action::Redo) {
            return Some(self.undo(action == Action::Redo));
        }
        if self.source_shown {
            match action {
                Action::Undo => return Some(self.undo(false)),
                Action::Redo => return Some(self.undo(true)),
                Action::Escape if !self.query.is_empty() => {
                    let clear = self.update(Message::SearchChanged(String::new()));
                    return Some(Task::batch([
                        clear,
                        operation::focus(self.editor_id.clone()),
                    ]));
                }
                _ => {}
            }
        }
        let task = match action {
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize | Action::ZoomToFit => self.update(Message::ActualSize),
            Action::Find => {
                if self.search_in_more.get() {
                    self.overflow_open = true;
                }
                operation::focus(self.search_id.clone())
            }
            Action::FindNext => self.update(Message::NextMatch),
            Action::FindPrevious => self.update(Message::PreviousMatch),
            Action::Inspector => self.update(Message::ToggleInspector),
            Action::Export => self.update(Message::Export),
            Action::Print => self.update(Message::Print),
            Action::HideSidebar if self.contents => {
                self.contents = false;
                Task::none()
            }
            Action::Escape if self.export_open() => self.update(Message::ExportCancel),
            Action::Escape if self.inspector => {
                self.inspector = false;
                Task::none()
            }
            Action::Escape if !self.query.is_empty() => {
                self.update(Message::SearchChanged(String::new()))
            }
            _ => return None,
        };
        Some(task)
    }

    pub fn view(&self, theme: &Theme) -> Element<'_, Message> {
        let body: Element<'_, Message> = match &self.error {
            Some(error) => container(component::empty_state(
                Icon::Error,
                crate::fl!("markdown-read-failed"),
                error.as_str(),
            ))
            .width(Fill)
            .height(Fill)
            .style(style::surface)
            .into(),
            None => match &self.source {
                Some(source) if self.source_shown => self.source_view(theme, source),
                // A text file not read yet.
                _ if !self.kind.laid_out() => container(iced::widget::space())
                    .width(Fill)
                    .height(Fill)
                    .style(style::surface)
                    .into(),
                _ => self.document(theme),
            },
        };
        // Hidden contents leave an empty slot, so the document keeps its place among the widgets.
        let (contents, handle): (Element<'_, Message>, Element<'_, Message>) = if self.contents {
            (
                container(self.contents_view())
                    .clip(true)
                    .width(self.contents_width.value)
                    .height(Fill)
                    .style(style::side)
                    .into(),
                ui::resize::handle(Message::ContentsResized).into(),
            )
        } else {
            (iced::widget::space().into(), iced::widget::space().into())
        };
        let (top, bottom) = component::bar_insets(false);
        let body = iced::widget::row![
            component::between_bars(contents, top, bottom),
            component::between_bars(handle, top, bottom),
            body
        ]
        .into();
        let bars = component::window_bars(
            self.toolbar(),
            None,
            body,
            self.pointer_inside || self.export_open() || self.export_menu || self.overflow_open,
        );
        // The panels on the right run the window's whole height, and the
        // bars end where they begin. They keep their side in every language.
        let mut window = iced::widget::row![bars].height(Fill);
        if self.inspector {
            window = window.push(info::inspector(
                crate::fl!("markdown-inspector"),
                Message::ToggleInspector,
                self.inspector_view(),
                self.inspector_width.value,
                Message::InspectorResized,
            ));
        }
        let page = container(window)
            .width(Fill)
            .height(Fill)
            .style(style::surface);
        let page: Element<'_, Message> = match &self.notice {
            Some(notice) => component::snackbar(page, notice, Message::DismissNotice),
            None => page.into(),
        };
        match self.export.as_ref().filter(|choice| choice.open) {
            Some(choice) => self.export_dialog(page, choice),
            None => page,
        }
    }

    fn export_open(&self) -> bool {
        self.export.as_ref().is_some_and(|choice| choice.open)
    }

    fn export_dialog<'a>(
        &'a self,
        page: Element<'a, Message>,
        choice: &'a ExportChoice,
    ) -> Element<'a, Message> {
        let (width, height) = self.picture_size(picture_scale(&choice.size));
        ui::export::dialog(
            page,
            ui::export::Dialog {
                format: &choice.format,
                quality: &choice.quality,
                sizes: Some(ui::export::Sizes {
                    options: PICTURE_SIZES,
                    chosen: &choice.size,
                    note: crate::fl!(
                        "markdown-export-size",
                        width = (width as u32),
                        height = (height as u32)
                    ),
                }),
                on_format: Message::ExportFormat,
                on_quality: Message::ExportQuality,
                on_size: Message::ExportSize,
                on_cancel: Message::ExportCancel,
                on_choose: Message::ExportChoose,
            },
        )
    }

    /// The picture's size in pixels at `scale`, scaled down to the longest
    /// side a picture may have.
    fn picture_size(&self, scale: f32) -> (f32, f32) {
        let scale = fitting_scale(self.export_height, scale);
        (
            (MAX_WIDTH * self.zoom() * scale).round(),
            (self.export_height * scale).round(),
        )
    }

    /// The document as the picture draws it: the page at its full width
    /// on the page color, without matches marked.
    fn picture_page(&self, theme: &Theme) -> Element<'_, Message> {
        container(self.rendered(theme, "", &self.unmarked, true))
            .width(MAX_WIDTH * self.zoom())
            .padding([32, 40])
            .style(style::surface)
            .into()
    }

    /// How tall the picture is, in points.
    fn measure(&self) -> Option<f32> {
        let theme = self.theme.borrow().clone()?;
        let renderer = picture_renderer()?;
        let mut page = self.picture_page(&theme);
        Some(laid_out_height(
            &mut page,
            &renderer,
            MAX_WIDTH * self.zoom(),
        ))
    }

    /// Prints the document, drawn on pages of paper.
    fn print(&mut self) -> Task<Message> {
        if self.page.items.is_empty() || self.loading {
            return Task::none();
        }
        let title = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match self.draw_printout() {
            Ok(printout) => Task::perform(printout.print(title), Message::PrintFinished),
            Err(error) => {
                self.notice = Some(error);
                Task::none()
            }
        }
    }

    /// The document as printed: `width` pixels wide on the paper's white,
    /// without matches marked.
    fn print_page(&self, theme: &Theme, width: f32) -> Element<'_, Message> {
        container(self.rendered(theme, "", &self.unmarked, true))
            .width(width)
            .into()
    }

    /// The document drawn on pages within the paper's margins, a page at
    /// a time, each ending between lines. It is drawn light, in the
    /// window's accent, whatever the window's theme.
    fn draw_printout(&self) -> Result<print::Printout, String> {
        use iced::advanced::Renderer as _;
        use iced::advanced::renderer::Headless;
        let failed = || crate::fl!("markdown-draw-failed");
        let theme = self.theme.borrow().clone().ok_or_else(failed)?;
        let scheme = ui::Scheme::of(&theme);
        let theme = if scheme.dark {
            ui::scheme::theme("Apochromatic".to_owned(), scheme.seed, false)
        } else {
            theme
        };
        let scheme = ui::Scheme::of(&theme);
        let mut renderer = picture_renderer().ok_or_else(failed)?;
        let paper = print::paper();
        let width = (paper.width - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL;
        let height = laid_out_height(&mut self.print_page(&theme, width), &renderer, width);
        let scale = print::DOTS_PER_PIXEL;
        let dots_wide = (width * scale).round() as u32;
        let row_bytes = dots_wide as usize * 4;
        let total = (height * scale).ceil() as usize;
        let page_rows = ((paper.height - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL * scale)
            .floor() as usize;
        // How far down a page's top may start, past blank rows.
        let lead_room = page_rows / 8;
        // Pages end at gaps two pixels tall or more, as between lines.
        let gap = (2.0 * scale).round() as usize;
        let mut ui = iced_runtime::UserInterface::build(
            self.print_page(&theme, width),
            iced::Size::new(width, height),
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let style = iced::advanced::renderer::Style {
            text_color: scheme.on_surface,
        };
        let mut found = Pictures(Vec::new());
        ui.operate(&renderer, &mut found);
        // In rows of dots; one taller than a page is cut wherever it must.
        let pictures: Vec<std::ops::Range<usize>> = found
            .0
            .iter()
            .map(|&(above, below)| {
                (above * scale).floor() as usize..(below * scale).ceil() as usize
            })
            .filter(|picture| picture.len() <= page_rows)
            .collect();
        let printout = print::Printout::new();
        let mut top = 0;
        while top < total {
            let rows = (page_rows + lead_room).min(total - top);
            // A page starts past blank rows, up to a picture's top.
            let to_picture = pictures
                .iter()
                .filter(|picture| picture.end > top)
                .map(|picture| picture.start.saturating_sub(top))
                .min()
                .unwrap_or(rows);
            renderer.with_translation(iced::Vector::new(0.0, -(top as f32) / scale), |renderer| {
                ui.draw(renderer, &theme, &style, iced::mouse::Cursor::Unavailable);
            });
            let pixels = renderer.screenshot(
                iced::Size::new(dots_wide, rows as u32),
                scale,
                iced::Color::WHITE,
            );
            let lead = print::plain_rows(
                &pixels,
                dots_wide as usize,
                lead_room.min(rows).min(to_picture),
            );
            let left = total - top - lead;
            if left == 0 {
                break;
            }
            let end = if left <= page_rows {
                left
            } else {
                let start = top + lead;
                let on_page: Vec<std::ops::Range<usize>> = pictures
                    .iter()
                    .filter(|picture| picture.end > start && picture.start < start + page_rows)
                    .map(|picture| picture.start.saturating_sub(start)..picture.end - start)
                    .collect();
                print::page_end(
                    &pixels[lead * row_bytes..],
                    dots_wide as usize,
                    page_rows,
                    gap,
                    &on_page,
                )
            };
            let picture = apochromatic_pdf::engine::Bitmap {
                width: dots_wide,
                height: end as u32,
                pixels: pixels[lead * row_bytes..(lead + end) * row_bytes].to_vec(),
            };
            let page_top = paper.height - print::MARGIN;
            let tall = end as f32 / scale * print::POINTS_PER_PIXEL;
            printout.add(print::Page {
                picture,
                size: paper,
                place: apochromatic_pdf::geometry::Rect::new(
                    print::MARGIN,
                    page_top - tall,
                    paper.width - print::MARGIN,
                    page_top,
                ),
            });
            top += lead + end;
        }
        // Text is drawn from paragraphs the interface owns, so it lives
        // until the last page is taken.
        drop(ui);
        Ok(printout)
    }

    /// Draws the document into a picture and saves it at `target`.
    fn export_to(&mut self, target: PathBuf) -> Task<Message> {
        let Some(choice) = self.export.clone() else {
            return Task::none();
        };
        let Some(format) = crate::image::editor::format_for_choice(&choice.format, &choice.quality)
        else {
            return Task::none();
        };
        let frame = match self.draw_picture(picture_scale(&choice.size)) {
            Ok(frame) => frame,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let original = self.path.clone();
        Task::perform(
            crate::image::editor::spawn(move || {
                crate::image::editor::export(
                    &original,
                    false,
                    &target,
                    format,
                    (frame.width, frame.height),
                    &frame.pixels,
                )
                .map(|()| target)
            }),
            |result| {
                Message::Exported(result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))))
            },
        )
    }

    fn draw_picture(&self, scale: f32) -> Result<apochromatic_image::decode::Frame, String> {
        use iced::advanced::renderer::Headless;
        let failed = || crate::fl!("markdown-draw-failed");
        let theme = self.theme.borrow().clone().ok_or_else(failed)?;
        let mut renderer = picture_renderer().ok_or_else(failed)?;
        let height = self.measure().ok_or_else(failed)?;
        let width = MAX_WIDTH * self.zoom();
        let scale = fitting_scale(height, scale);
        let bounds = iced::Size::new(width, height);
        let mut ui = iced_runtime::UserInterface::build(
            self.picture_page(&theme),
            bounds,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let scheme = ui::Scheme::of(&theme);
        ui.draw(
            &mut renderer,
            &theme,
            &iced::advanced::renderer::Style {
                text_color: scheme.on_surface,
            },
            iced::mouse::Cursor::Unavailable,
        );
        let size = iced::Size::new(
            (width * scale).round() as u32,
            (height * scale).round() as u32,
        );
        // Text is drawn from paragraphs the interface owns, so it must still
        // be alive when the picture is taken.
        let pixels = renderer.screenshot(size, scale, scheme.surface);
        drop(ui);
        Ok(apochromatic_image::decode::Frame {
            width: size.width,
            height: size.height,
            pixels,
            delay: Duration::ZERO,
        })
    }

    /// The rendered document, with the matches of `query` marked; for paper or a picture, all of it is laid out.
    fn rendered<'a>(
        &'a self,
        theme: &Theme,
        query: &'a str,
        found: &'a find::Found,
        printed: bool,
    ) -> Element<'a, Message> {
        let scheme = ui::Scheme::of(theme);
        let editable = self.editable() && !printed;
        let inline = self.inline.as_ref().filter(|_| editable);
        let current = self.current.and_then(|current| found.leaf(current));
        let eye = if printed {
            lazy::Eye::whole()
        } else {
            Rc::clone(&self.eye)
        };
        let viewer = viewer::Viewer {
            eye,
            settings: settings(theme, SIZES[self.size], &self.editing),
            inline,
            caret: scheme.primary,
            selection: ui::faded(scheme.primary, 0.3),
            images: &self.images,
            finder: find::Finder::new(
                query,
                self.current,
                found,
                ui::faded(scheme.tertiary, 0.35),
                ui::faded(scheme.primary, 0.6),
            ),
            highlights: &self.highlights,
            dark: scheme.dark,
            zoom: self.zoom(),
            formats: if editable { self.formats() } else { None },
            link_id: self.link_id.clone(),
            tasks: self.page.tasks,
            editable,
            table: if editable { self.table_bar() } else { None },
            picture: if editable { self.picture_bar() } else { None },
            kept: [inline.map(|inline| inline.index), self.goal, current]
                .into_iter()
                .flatten()
                .collect(),
            goal: self.goal.filter(|_| !printed),
        };
        Rc::new(viewer).document(&self.page.items)
    }

    /// The table of contents, beside the document.
    fn contents_view(&self) -> Element<'_, Message> {
        let title = container(ui::styled(crate::fl!("pdf-tab-contents"), Type::TitleSmall))
            .padding([12, 24]);
        let entries = &self.page.outline;
        if entries.is_empty() {
            let none = component::empty_state(
                Icon::Toc,
                crate::fl!("pdf-no-outline"),
                crate::fl!("pdf-no-outline-detail"),
            );
            return column![title, none].into();
        }
        let least = entries.iter().map(|entry| entry.level).min().unwrap_or(1);
        let list = lazy::Column::new(
            Rc::clone(&self.contents_eye),
            entries.len(),
            |_, _| CONTENTS_ROW,
            move |index, _| {
                let entry = &entries[index];
                component::content_list_row(
                    None,
                    entry.title.as_str(),
                    f32::from(entry.level.saturating_sub(least)) * 12.0,
                    self.goal == Some(entry.at),
                    Some(Message::GoTo(entry.at)),
                )
                .height(CONTENTS_ROW)
                .into()
            },
        )
        .spacing(2.0)
        .outermost();
        let list = component::scroll(container(list).padding(12).width(Fill)).height(Fill);
        column![title, list].into()
    }

    fn document(&self, theme: &Theme) -> Element<'_, Message> {
        *self.theme.borrow_mut() = Some(theme.clone());
        let zoom = self.zoom();
        // Beside the source, the search is the editor's.
        let document = if self.source_shown {
            self.rendered(theme, "", &self.unmarked, false)
        } else {
            self.rendered(theme, &self.query, &self.found, false)
        };
        // Pad the page inside the scroller so the text moves under floating bars.
        let top = 32.0 + component::bar_insets(false).0;
        let width = if self.full_width {
            f32::INFINITY
        } else {
            MAX_WIDTH * zoom
        };
        // The page keeps its width as the text changes.
        let page = container(document)
            .width(Fill)
            .max_width(width)
            .padding(Padding {
                top,
                right: 40.0,
                bottom: 32.0,
                left: 40.0,
            });
        // The page is always in a mouse area, so starting to edit keeps what each paragraph remembers.
        let mut page = iced::widget::mouse_area(container(page).center_x(Fill));
        if self.inline.is_some() {
            page = page.on_press(Message::PressOutside);
        }
        let scroll = component::scroll(page)
            .id(self.scroll_id.clone())
            .width(Fill)
            .height(Fill);
        container(find::held(
            Rc::clone(&self.eye),
            self.scroll_id.clone(),
            scroll,
        ))
        .style(style::page)
        .into()
    }

    /// The editor with its status line under it, beside the document for Markdown.
    fn source_view<'a>(
        &'a self,
        theme: &Theme,
        source: &'a source::Source,
    ) -> Element<'a, Message> {
        let look = source_editor::Look {
            font: self.editing.font,
            size: SIZES[self.size] * EDITOR_SCALE,
            syntax: self.kind.syntax(),
            padding: Padding {
                top: 12.0 + component::bar_insets(false).0,
                right: 16.0,
                bottom: 12.0,
                left: 16.0,
            },
            id: Some(self.editor_id.clone()),
        };
        let editor = column![
            source.editor.view(look).map(Message::Source),
            source.status_line(self.loading),
        ]
        .width(Fill)
        .height(Fill);
        if !self.kind.laid_out() {
            return editor.into();
        }
        // Side by side as the text runs, in every language.
        ui::resize::split(
            editor,
            container(self.document(theme)).width(Fill),
            self.source_share,
            Message::SourceSplit,
        )
        .on_release(|| Message::SourceSplitDone)
        .into()
    }

    /// The toolbar, with buttons that do not fit in a "More" menu before the window's own buttons.
    fn toolbar(&self) -> Element<'_, Message> {
        component::toolbar(iced::widget::responsive(move |size| {
            self.toolbar_at(size.width)
        }))
    }

    fn toolbar_at(&self, width: f32) -> Element<'_, Message> {
        let _fixed = crate::ui::dir::fixed();
        let found = self.matches;
        let matches = if self.query.trim().is_empty() {
            String::new()
        } else if found == 0 {
            crate::fl!("markdown-not-found")
        } else {
            crate::fl!(
                "markdown-match",
                current = (self.current.map_or(0, |current| current.min(found - 1) + 1)),
                total = found
            )
        };
        let has_matches = found > 0;
        use ui::toolbar::{Priority, Tool, Toolbar};
        let mut bar = Toolbar::new(
            width,
            self.fullscreen,
            Message::ToggleFullscreen,
            Message::CloseWindow,
        );
        bar.group([ui::toolbar::open_file(Message::Open)], Priority::Open);
        if self.kind != Kind::Text {
            bar.tool(
                Tool::new(
                    if self.contents {
                        Icon::LeftPanelClose
                    } else {
                        Icon::LeftPanelOpen
                    },
                    crate::fl!("pdf-tab-contents"),
                    Some(Message::ToggleContents),
                )
                .selected(self.contents),
                Priority::Inspect,
            );
        }
        bar.view();
        bar.zoom(
            (
                crate::fl!("markdown-smaller-text"),
                (self.size > 0).then_some(Message::ZoomOut),
            ),
            crate::fl!(
                "markdown-zoom",
                percent = ((self.zoom() * 100.0).round() as i64)
            ),
            (crate::fl!("markdown-actual-size"), Message::ActualSize),
            (
                crate::fl!("markdown-larger-text"),
                (self.size + 1 < SIZES.len()).then_some(Message::ZoomIn),
            ),
        );
        if self.kind.laid_out() {
            bar.tool(
                Tool::new(
                    Icon::WidthNormal,
                    crate::fl!("markdown-limit-width"),
                    Some(Message::ToggleFullWidth),
                )
                .selected(!self.full_width),
                Priority::Fit,
            );
            bar.divided();
        }

        bar.actions();
        bar.search(
            text_input(&crate::fl!("markdown-search"), &self.query)
                .align_x(crate::ui::dir::input_align(&self.query))
                .id(self.search_id.clone())
                .on_input(Message::SearchChanged)
                .on_submit(Message::NextMatch),
            matches,
            has_matches.then_some((Message::PreviousMatch, Message::NextMatch)),
            &self.search_in_more,
        );
        if self.kind.laid_out() {
            let printable = !self.page.items.is_empty() && !self.loading;
            bar.edit(
                crate::fl!("markdown-edit-source"),
                self.source_shown,
                (!self.loading).then_some(Message::ToggleSource),
            );
            bar.push(
                ui::export::menu(
                    crate::fl!("markdown-export"),
                    printable.then_some(Message::Export),
                    printable.then_some(Message::Print),
                    self.export_menu,
                    Message::ExportMenu,
                ),
                component::TOOL_WIDTH,
                Priority::Export,
            );
        }
        if self.has_pages {
            bar.edit(
                crate::fl!("markdown-edit-source"),
                true,
                Some(Message::ShowPages),
            );
        }
        bar.tool(
            Tool::new(
                Icon::Info,
                crate::fl!("markdown-inspector"),
                Some(Message::ToggleInspector),
            )
            .selected(self.inspector),
            Priority::Inspect,
        );
        bar.options(
            Message::ToggleFloatingBars,
            (crate::fl!("markdown-settings"), Message::OpenSettings),
        );
        bar.finish(
            self.overflow_open,
            Message::Overflow(!self.overflow_open),
            Message::Overflow(false),
        )
    }

    fn inspector_view(&self) -> Element<'_, Message> {
        let (words, lines) = self.counts;
        let mut document = vec![
            (crate::fl!("markdown-words"), words.to_string()),
            (crate::fl!("markdown-lines"), lines.to_string()),
        ];
        let heading = match self.kind.laid_out() {
            true => {
                document.push((
                    crate::fl!("markdown-pictures"),
                    self.images_requested.len().to_string(),
                ));
                crate::fl!("markdown-document")
            }
            false => crate::fl!("editor-text"),
        };
        let width = self.inspector_width.value;
        let mut content = crate::column![
            info::file_view(
                &self.path,
                crate::fl!("markdown-file"),
                width,
                None,
                Vec::new()
            ),
            info::section(heading, document, width),
        ]
        .spacing(8);
        if self.source.is_none() {
            return content.into();
        }
        content = content.push(info::heading(crate::fl!("editor-revert-to")));
        if self.versions.is_empty() {
            content = content.push(
                ui::styled(crate::fl!("editor-no-versions-kept"), Type::BodyMedium)
                    .style(style::on_surface_variant),
            );
        }
        for version in &self.versions {
            content = content.push(
                crate::row![
                    ui::icon::symbol(Icon::History, 20.0),
                    crate::column![
                        ui::styled(versions::describe_age(version.saved_at), Type::BodyMedium),
                        ui::styled(crate::info::human_size(version.size), Type::BodySmall)
                            .style(style::on_surface_variant),
                    ]
                    .width(Fill),
                    ui::button(button::Kind::Outlined, crate::fl!("editor-revert"))
                        .on_press(Message::Revert(version.clone())),
                ]
                .spacing(12)
                .align_y(Center),
            );
        }
        content.into()
    }
}

/// Inline menus render above the toolbar. Exclude the covered part of the
/// page from their anchors, even when the document scrolls beneath it.
fn overlay_area(viewport: &iced::Rectangle) -> iced::Rectangle {
    let top = component::bar_insets(false).0;
    iced::Rectangle {
        y: viewport.y + top,
        height: (viewport.height - top).max(0.0),
        ..*viewport
    }
}

/// The bar over a selection in the document: styles lit while all of it has them, plain text, a link, and paragraph formats.
fn format_bar<'a>(session: u64, formats: &Formats, link_id: Id) -> Element<'a, Message> {
    let edit = move |edit| Message::Inline(session, edit);
    // Tooltips go above, as the bar may sit below the selection.
    let tool = |glyph, label, selected, message| {
        component::tip_above(
            ui::icon_button(glyph).selected(selected).on_press(message),
            label,
        )
    };
    let mut bar = crate::line![].spacing(2).align_y(Center);
    if let Some(address) = &formats.linking {
        let link = move |edit| Message::Link(session, edit);
        let field = text_input(&crate::fl!("markdown-format-link-address"), address)
            .id(link_id)
            .align_x(crate::ui::dir::input_align(address))
            .on_input(move |typed| link(LinkEdit::Typed(typed)))
            .on_submit(link(LinkEdit::Apply))
            .style(style::bare_field)
            .padding([0, 4])
            .width(280)
            .size(Type::BodyLarge.size())
            .font(Type::BodyLarge.font(false));
        bar = bar
            .push(ui::icon::symbol(Icon::Link, 20.0))
            .push(field)
            .push(tool(
                Icon::Check,
                crate::fl!("markup-apply"),
                false,
                link(LinkEdit::Apply),
            ));
        if matches!(formats.link, Some(Some(_))) {
            bar = bar.push(tool(
                Icon::LinkOff,
                crate::fl!("markdown-format-unlink"),
                false,
                link(LinkEdit::Remove),
            ));
        }
        bar = bar.push(tool(
            Icon::Close,
            crate::fl!("common-cancel"),
            false,
            link(LinkEdit::Cancel),
        ));
        return bar_box(bar.padding(crate::ui::dir::padding(0.0, 0.0, 0.0, 8.0)));
    }
    if let Some(styles) = formats.styles {
        let labels = [
            (Icon::FormatBold, crate::fl!("markup-text-bold")),
            (Icon::FormatItalic, crate::fl!("markup-text-italic")),
            (
                Icon::FormatStrikethrough,
                crate::fl!("markup-style-strikethrough"),
            ),
            (Icon::Code, crate::fl!("markdown-format-code")),
        ];
        for (((glyph, label), toggle), on) in
            labels.into_iter().zip(inline::Toggle::ALL).zip(styles)
        {
            bar = bar.push(tool(glyph, label, on, edit(leaf::Edit::Style(toggle))));
        }
        bar = bar.push(tool(
            Icon::FormatClear,
            crate::fl!("markdown-format-plain"),
            false,
            edit(leaf::Edit::Plain),
        ));
    }
    if let Some(link) = &formats.link {
        bar = bar.push(tool(
            Icon::Link,
            crate::fl!("markdown-format-link"),
            link.is_some(),
            edit(leaf::Edit::Link),
        ));
    }
    let kinds = &formats.kinds;
    let reformat = move |format| Message::Reformat(session, format);
    let mut blocks: Vec<Element<'a, Message>> = Vec::new();
    if block::allowed(kinds, block::Format::Heading(None)) {
        let levels = [None, Some(1), Some(2), Some(3)];
        let name = |level: Option<u8>| match level {
            Some(level) => crate::fl!("markdown-format-heading", level = level),
            None => crate::fl!("markdown-format-body"),
        };
        let current = levels
            .into_iter()
            .find(|level| block::all(kinds, block::Format::Heading(*level)));
        let entries = levels
            .into_iter()
            .map(|level| {
                ui::dropdown::Entry::item(name(level), reformat(block::Format::Heading(level)))
                    .checked(current == Some(level))
            })
            .collect();
        let label = current.map_or_else(|| crate::fl!("markup-text-style"), name);
        blocks.push(
            ui::dropdown::menu(label, entries)
                .tip(crate::fl!("markup-text-style"))
                .into(),
        );
    }
    for (format, glyph, label) in BLOCKS {
        if block::allowed(kinds, format) {
            blocks.push(tool(
                glyph,
                label(),
                block::all(kinds, format),
                reformat(format),
            ));
        }
    }
    if formats.rule {
        blocks.push(tool(
            Icon::HorizontalRule,
            crate::fl!("markdown-format-rule"),
            false,
            Message::Rule(session),
        ));
        blocks.push(tool(
            Icon::GridOn,
            crate::fl!("markdown-table-insert"),
            false,
            Message::InsertTable(session),
        ));
        blocks.push(tool(
            Icon::Image,
            crate::fl!("markdown-image-insert"),
            false,
            Message::InsertPicture(session),
        ));
    }
    if !blocks.is_empty() {
        if formats.styles.is_some() {
            bar = bar.push(component::toolbar_divider());
        }
        for element in blocks {
            bar = bar.push(element);
        }
    }
    bar_box(bar)
}

/// The bar over the table the caret is in, for its rows, columns and alignment.
fn table_bar<'a>(here: TableBar) -> Element<'a, Message> {
    use ui::dropdown::Entry;
    let edit = move |edit| Message::Table(here.session, edit);
    let tool = |glyph, label, selected, message| {
        component::tip_above(
            ui::icon_button(glyph).selected(selected).on_press(message),
            label,
        )
    };
    let mut rows = Vec::new();
    if !here.header {
        rows.push(Entry::item(
            crate::fl!("markdown-table-row-above"),
            edit(table::Edit::RowAbove),
        ));
    }
    rows.push(Entry::item(
        crate::fl!("markdown-table-row-below"),
        edit(table::Edit::RowBelow),
    ));
    if !here.header {
        rows.push(Entry::item(
            crate::fl!("markdown-table-row-delete"),
            edit(table::Edit::DeleteRow),
        ));
    }
    let columns = vec![
        Entry::item(
            crate::fl!("markdown-table-column-left"),
            edit(table::Edit::ColumnLeft),
        ),
        Entry::item(
            crate::fl!("markdown-table-column-right"),
            edit(table::Edit::ColumnRight),
        ),
        Entry::item(
            crate::fl!("markdown-table-column-delete"),
            edit(table::Edit::DeleteColumn),
        ),
    ];
    let mut bar = crate::line![]
        .spacing(2)
        .align_y(Center)
        .push(ui::dropdown::menu(crate::fl!("markdown-table-row"), rows))
        .push(ui::dropdown::menu(
            crate::fl!("markdown-table-column"),
            columns,
        ))
        .push(component::toolbar_divider());
    let aligns = [
        (
            table::Align::Left,
            Icon::FormatAlignLeft,
            crate::fl!("markdown-table-align-left"),
        ),
        (
            table::Align::Center,
            Icon::FormatAlignCenter,
            crate::fl!("markdown-table-align-center"),
        ),
        (
            table::Align::Right,
            Icon::FormatAlignRight,
            crate::fl!("markdown-table-align-right"),
        ),
    ];
    for (align, glyph, label) in aligns {
        let on = here.align == align;
        // Picked again, an alignment goes back to the default.
        let to = if on { table::Align::None } else { align };
        bar = bar.push(tool(glyph, label, on, edit(table::Edit::Align(to))));
    }
    bar = bar.push(component::toolbar_divider()).push(tool(
        Icon::Delete,
        crate::fl!("markdown-table-delete"),
        false,
        edit(table::Edit::Delete),
    ));
    bar_box(bar)
}

/// The box of a format bar, which lies over the page.
fn bar_box<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .height(component::SECONDARY_HEIGHT)
        .padding([0, 4])
        .align_y(Center)
        .style(style::menu)
        .into()
}

/// The parsed spans of the paragraph being edited, each with its text as edited.
fn edited_spans(
    parsed: &[text::Span<'static, markdown::Uri>],
    leaf: &inline::Leaf,
) -> Vec<text::Span<'static, markdown::Uri>> {
    let mut texts = vec![String::new(); parsed.len()];
    let mut trailing = String::new();
    for piece in &leaf.pieces {
        let shown = &leaf.text[piece.shown.clone()];
        match texts.get_mut(piece.span) {
            Some(text) => text.push_str(shown),
            None => trailing.push_str(shown),
        }
    }
    let mut spans: Vec<_> = parsed
        .iter()
        .zip(texts)
        .map(|(span, text)| text::Span {
            text: text.into(),
            ..span.clone()
        })
        .collect();
    if !trailing.is_empty() {
        spans.push(text::Span::new(trailing));
    }
    spans
}

/// Where byte `at` of `text` is as the editor counts: by line, and bytes into it.
fn position_of(text: &str, at: usize) -> Position {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
    Position {
        line: text[..at].matches('\n').count(),
        column: text[start..at].trim_end_matches('\r').len(),
    }
}

/// The byte of `text` at the editor's `position`.
fn offset_of(text: &str, position: Position) -> usize {
    let start: usize = text
        .split_inclusive('\n')
        .take(position.line)
        .map(str::len)
        .sum();
    (start + position.column).min(text.len())
}

/// Markdown in the M3 type and color roles, at `size`.
fn settings(theme: &Theme, size: f32, editing: &source::Editing) -> markdown::Settings {
    let scheme = ui::Scheme::of(theme);
    let style = markdown::Style {
        font: editing.document,
        inline_code_font: editing.font,
        code_block_font: editing.font,
        inline_code_highlight: iced::advanced::text::Highlight {
            background: scheme.page.strong_fill.into(),
            border: iced::border::rounded(ui::shape::EXTRA_SMALL),
        },
        inline_code_color: scheme.page.ink,
        link_color: link_color(&scheme),
        ..markdown::Style::from(theme)
    };
    markdown::Settings::with_text_size(size, style)
}

/// The accent for link text, taken toward the text color only as far as it needs to read on the page.
fn link_color(scheme: &ui::Scheme) -> iced::Color {
    let luminance = |color: iced::Color| {
        let linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let page = luminance(scheme.surface);
    let contrast = |color: iced::Color| {
        let text = luminance(color);
        (text.max(page) + 0.05) / (text.min(page) + 0.05)
    };
    (0..=10)
        .map(|step| ui::blend(scheme.seed, scheme.on_surface, step as f32 / 10.0))
        .find(|color| contrast(*color) >= 4.5)
        .unwrap_or(scheme.on_surface)
}

fn picture_scale(choice: &str) -> f32 {
    PICTURE_SIZES
        .iter()
        .find(|(id, ..)| *id == choice)
        .map_or(1.0, |(.., scale)| *scale)
}

/// `scale`, or less, so a picture `height` points tall fits the longest
/// side a picture may have.
fn fitting_scale(height: f32, scale: f32) -> f32 {
    if height * scale > PICTURE_SIDE {
        PICTURE_SIDE / height
    } else {
        scale
    }
}

/// Where the document's pictures are, as their tops and bottoms.
struct Pictures(Vec<(f32, f32)>);

impl iced::advanced::widget::Operation for Pictures {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
        if id == Some(&PICTURE) {
            self.0.push((bounds.y, bounds.y + bounds.height));
        }
    }
}

/// How tall `page` is, laid out `width` wide.
fn laid_out_height(page: &mut Element<'_, Message>, renderer: &iced::Renderer, width: f32) -> f32 {
    let mut tree = iced::advanced::widget::Tree::new(&*page);
    let node = page.as_widget_mut().layout(
        &mut tree,
        renderer,
        &iced::advanced::layout::Limits::new(
            iced::Size::ZERO,
            iced::Size::new(width, f32::INFINITY),
        ),
    );
    node.size().height.ceil()
}

/// A renderer that draws on the CPU, into pictures rather than a window.
fn picture_renderer() -> Option<iced::Renderer> {
    use iced::advanced::renderer::Headless;
    iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
}

/// The bar over the selected picture: its description, and buttons to edit its file, choose another, and delete it.
fn picture_bar<'a>(here: PictureBar) -> Element<'a, Message> {
    let session = here.session;
    let edit = move |edit| Message::Picture(session, edit);
    let tool = |glyph, label, message| {
        component::tip_above(ui::icon_button(glyph).on_press(message), label)
    };
    let field = text_input(&crate::fl!("markdown-image-description"), &here.description)
        .align_x(crate::ui::dir::input_align(&here.description))
        .on_input(move |typed| edit(PictureEdit::Describe(typed)))
        .on_submit(edit(PictureEdit::Described))
        .style(style::bare_field)
        .padding([0, 4])
        .width(220)
        .size(Type::BodyLarge.size())
        .font(Type::BodyLarge.font(false));
    let mut bar = crate::line![].spacing(2).align_y(Center).push(field);
    if here.typing {
        bar = bar.push(tool(
            Icon::Check,
            crate::fl!("markup-apply"),
            edit(PictureEdit::Described),
        ));
    }
    bar = bar.push(component::toolbar_divider());
    if here.file {
        bar = bar.push(tool(
            Icon::Edit,
            crate::fl!("markdown-image-edit"),
            edit(PictureEdit::Open),
        ));
    }
    bar = bar
        .push(tool(
            Icon::PhotoLibrary,
            crate::fl!("markdown-image-replace"),
            Message::ReplacePicture(session),
        ))
        .push(tool(
            Icon::Delete,
            crate::fl!("markdown-image-delete"),
            Message::Inline(session, leaf::Edit::Delete(0..0)),
        ));
    bar_box(bar.padding(crate::ui::dir::padding(0.0, 0.0, 0.0, 8.0)))
}

fn go_button<'b>() -> Element<'b, ()> {
    ui::button(button::Kind::Filled, crate::fl!("markdown-link-go"))
        .height(24.0)
        .on_press(())
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(text: &str) -> Opened {
        Opened {
            text: text.into(),
            drawing: Drawing::of(text, Kind::Markdown, Path::new("notes.md")),
            source: None,
            part: false,
        }
    }

    #[test]
    fn local_targets_resolve_against_the_document() {
        let document = Path::new("/notes/readme.md");
        assert_eq!(
            local_target(document, "images/a.png"),
            Some(PathBuf::from("/notes/images/a.png"))
        );
        assert_eq!(
            local_target(document, "other.md#section"),
            Some(PathBuf::from("/notes/other.md"))
        );
        assert_eq!(
            local_target(document, "file:///tmp/x.md"),
            Some(PathBuf::from("/tmp/x.md"))
        );
        assert_eq!(local_target(document, "https://example.org/a.png"), None);
        assert_eq!(local_target(document, "mailto:someone@example.org"), None);
        assert_eq!(local_target(document, "#heading"), None);
    }

    #[test]
    fn pictures_are_written_from_the_document() {
        // An absolute path starts with a drive on Windows.
        let drive = if cfg!(windows) { "C:" } else { "" };
        let path = |path: &str| PathBuf::from(format!("{drive}{path}"));
        let document = path("/notes/trip/readme.md");
        assert_eq!(
            picture_address(&document, &path("/notes/trip/cat.png")),
            "cat.png"
        );
        assert_eq!(
            picture_address(&document, &path("/notes/trip/images/cat.png")),
            "images/cat.png"
        );
        assert_eq!(
            picture_address(&document, &path("/notes/cat.png")),
            "../cat.png"
        );
        assert_eq!(
            picture_address(&document, &path("/srv/cat.png")),
            format!("{drive}/srv/cat.png")
        );
    }

    #[test]
    fn host_names_are_web_addresses() {
        assert_eq!(
            web_address("example.run"),
            Some("https://example.run".into())
        );
        assert_eq!(
            web_address("www.example.org/a?b#c"),
            Some("https://www.example.org/a?b#c".into())
        );
        assert_eq!(web_address("images/a.png"), None);
        assert_eq!(web_address("./example.run"), None);
        assert_eq!(web_address("https://example.run"), None);
        assert_eq!(web_address("#heading"), None);
        assert_eq!(web_address("v1.2"), None);
    }

    #[test]
    fn tall_pictures_scale_down_to_fit() {
        assert_eq!(fitting_scale(1000.0, 2.0), 2.0);
        assert_eq!(fitting_scale(16383.0, 2.0), 1.0);
        assert!(fitting_scale(40000.0, 1.0) * 40000.0 <= PICTURE_SIDE);
    }

    #[test]
    fn every_kind_is_drawn_on_paper() {
        let table = "+----+-------+\n| aa | ``b`` |\n+----+-------+\n";
        let kinds = [
            (Kind::Markdown, "| a | b |\n|---|---|\n"),
            (Kind::Rst, table),
            (Kind::Asciidoc, "|===\n|a |`b`\n|===\n"),
        ];
        for (kind, text) in kinds {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("notes");
            let (mut window, _) = MarkdownWindow::open(path, kind, Editing::default());
            let drawing = Drawing::of(text, kind, Path::new("notes"));
            let _ = window.loaded(Opened {
                drawing,
                ..opened("")
            });
            let theme = ui::scheme::theme("Test".to_owned(), iced::Color::BLACK, false);
            *window.theme.borrow_mut() = Some(theme);
            // One row, whose lines must not make it as high as the page.
            let height = window.measure().unwrap();
            assert!(height < 200.0, "{kind:?} is {height} high");
            assert!(window.draw_printout().is_ok());
        }
    }

    #[test]
    fn finds_nested_images() {
        let source = "![one](a.png)\n\n> ![two](b.png)\n\n- item\n\n  ![three](c.svg)\n";
        let page = Page::new(commonmark::parse(source), page::slug);
        assert_eq!(page.pictures, ["a.png", "b.png", "c.svg"]);
    }

    #[test]
    fn text_editor_releases_the_input_and_preserves_the_file() {
        use iced::widget::text_editor::{Action, Edit};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sample.txt");
        let (mut window, _) = MarkdownWindow::open(path.clone(), Kind::Text, Editing::default());
        let contents = "Café\r\n日本語, العربية\r\n";
        let complete = |text: &str| Opened {
            text: text.into(),
            drawing: Drawing::of(text, Kind::Text, &path),
            source: Some(source::Source::new(text, false)),
            part: false,
        };
        let _ = window.loaded(Opened {
            source: Some(source::Source::head("Café", false)),
            part: true,
            ..complete("Café")
        });
        assert!(window.loading);
        let file = complete(contents);
        let input = Arc::downgrade(&file.text);
        let _ = window.loaded(file);
        assert!(!window.loading);
        assert!(input.upgrade().is_none());
        assert_eq!(&*window.markdown(), contents);
        let _ = window.update(Message::Source(source_editor::Message::Action(
            Action::Edit(Edit::Insert('!')),
        )));
        window.flush_now();
        let saved = format!("!{contents}");
        assert_eq!(std::fs::read(&path).unwrap(), saved.as_bytes());
        let saved_again = opened(&saved);
        let duplicate = Arc::downgrade(&saved_again.text);
        let _ = window.loaded(saved_again);
        assert!(duplicate.upgrade().is_none());
        assert_eq!(&*window.markdown(), saved);
        let _ = window.loaded(opened("changed elsewhere\r\n"));
        assert_eq!(&*window.markdown(), "changed elsewhere\r\n");
        // Restoring an earlier save externally has to replace the newer text too.
        let _ = window.loaded(opened(&saved));
        assert_eq!(&*window.markdown(), saved);
        let _ = window.update(Message::Reverted(Ok(contents.to_owned())));
        assert_eq!(&*window.markdown(), contents);
        assert!(window.text.is_empty());
    }

    #[test]
    fn switching_between_document_and_source_preserves_the_text() {
        for kind in [Kind::Markdown, Kind::Rst, Kind::Asciidoc] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("notes");
            let (mut window, _) = MarkdownWindow::open(path.clone(), kind, Editing::default());
            let contents = "Café\n\nGreek Ελληνικά\n";
            let file = Opened {
                drawing: Drawing::of(contents, kind, &path),
                ..opened(contents)
            };
            let input = Arc::downgrade(&file.text);
            let _ = window.loaded(file);
            assert!(input.upgrade().is_some());
            assert_eq!(&*window.markdown(), contents);
            for showing in [true, false, true] {
                let _ = window.update(Message::ToggleSource);
                assert_eq!(window.source_shown, showing);
                assert!(input.upgrade().is_none());
                assert_eq!(window.markdown().as_bytes(), contents.as_bytes());
            }
        }
    }

    #[test]
    fn a_web_pages_source_is_saved_before_its_pages_show() {
        use iced::widget::text_editor::{Action, Edit};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("page.html");
        std::fs::write(&path, "old").unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone(), Kind::Text, Editing::default());
        window.offer_pages(false);
        let _ = window.loaded(opened("old"));
        let _ = window.update(Message::Source(source_editor::Message::Action(
            Action::Edit(Edit::Insert('b')),
        )));
        let _ = window.update(Message::ShowPages);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "bold");
        assert!(matches!(window.take_effects()[..], [Effect::ShowPages]));
    }

    #[test]
    fn edits_are_drawn_away_from_the_editor_one_at_a_time() {
        use iced::widget::text_editor::{Action, Edit};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.md");
        let (mut window, _) = MarkdownWindow::open(path, Kind::Markdown, Editing::default());
        let _ = window.loaded(opened("one\n"));
        let _ = window.update(Message::ToggleSource);
        let typed = |window: &mut MarkdownWindow, character| {
            let _ = window.update(Message::Source(source_editor::Message::Action(
                Action::Edit(Edit::Insert(character)),
            )));
        };
        let drawing = |text: &str| Some(opened(text).drawing);

        typed(&mut window, 'a');
        let first = window.drawing.expect("an edit starts a drawing");
        // Typing on while it runs starts no other.
        typed(&mut window, 'b');
        assert_eq!(window.drawing, Some(first));
        // Its end shows it, and starts a drawing of the newest text.
        let _ = window.drawn(first, 1, drawing("aone\n"));
        assert_eq!(window.drawn, 1);
        let second = window.drawing.expect("the newest text is drawn next");
        assert_ne!(second, first);
        let _ = window.drawn(second, 2, drawing("abone\n"));
        assert_eq!((window.drawn, window.drawing), (2, None));
        assert_eq!(window.counts, (1, 1));

        // A drawing that ends after the source is hidden is of an older text and dropped.
        typed(&mut window, 'c');
        let third = window.drawing.expect("a drawing starts");
        let _ = window.update(Message::ToggleSource);
        let _ = window.drawn(third, 3, drawing("stale words here\n"));
        assert_eq!(window.counts, (1, 1));
        assert_eq!(window.drawing, None);
    }
}
