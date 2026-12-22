//! The window that shows a spreadsheet or a delimited text file as a grid.
//!
//! The file is read by [`worker`]'s threads, a block of rows at a time, and
//! only what is on screen and a little ahead of it is kept. The window holds
//! the place, the selection and the search; the grid widget draws them. See
//! `docs/decisions/0003-spreadsheets.md`.

mod bench;
mod cache;
mod card;
mod colors;
mod export;
mod fake;
mod model;
mod open;
mod text;
mod widget;
mod worker;

use std::cell::Cell as StdCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use std::time::{Duration, Instant};

use iced::widget::{Id, column, container, mouse_area, operation, space, text_editor, text_input};
use iced::{Center, Element, Fill, Padding, Point, Task, Theme};
use prev_sheet::{Cancel, Column, Hit, Query, Row, Unshown};

use cache::Key;
use card::{Card, Naming, Part};
use model::{Extent, Resolved, Selection, Viewer, ZOOMS};
use open::Tab;
use widget::{Grid, Hits, Input, Spot};
use worker::{Command, CopyFailure, Direction, Event, ReadRequest, Worker};

use crate::filetype::Sheets;
use crate::shortcuts::Action;
use crate::ui::button::{self, Kind, Shape};
use crate::ui::dropdown::{self, Entry};
use crate::ui::motion::{Motion, Spring};
use crate::ui::{self, Icon, Type, component, style};

/// The largest file the text editor takes, for "Open as text".
const LARGEST_TEXT: u64 = 32 * 1024 * 1024;
/// Height of the strip under the grid with the sheets and the status.
const STRIP: f32 = 32.0;
/// How long the view must rest before columns widen for what was read.
const REST: Duration = Duration::from_millis(180);
/// How far the strip of tabs fades at an edge with more behind it.
const TAB_FADE: f32 = 32.0;
/// Around a tab's name; the button itself brings 4 of it.
const TAB_SIDE: f32 = 12.0;

#[derive(Debug, Clone)]
pub enum Message {
    Worker(Event),
    Input(Input),
    /// Handled by the app, as in the other windows.
    ToggleFloatingBars,
    OpenSettings,
    Open,
    ToggleFullscreen,
    CloseWindow,
    Overflow(bool),
    ZoomIn,
    ZoomOut,
    ActualSize,
    SearchChanged(String),
    NextMatch,
    PreviousMatch,
    GoToChanged(String),
    GoToSubmitted,
    SelectSheet(usize),
    /// The strip of tabs moved: its offset, width and the tabs' own width.
    TabsMoved(f32, f32, f32),
    TabsWheel(iced::mouse::ScrollDelta),
    CloseCard,
    CopyCard,
    CardAction(Part, text_editor::Action),
    ExportMenu(bool),
    Export,
    ExportTo(u64, Result<Option<PathBuf>, String>),
    OpenAsText,
    Reload,
    DismissNotice,
}

/// Changes the app makes on the window's behalf.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Replace this window's grid with the text editor on the same file.
    OpenAsText(PathBuf),
}

/// What the pointer holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Select(Extent),
    Resize {
        column: Column,
        from: f32,
        width: f32,
    },
    Vertical {
        grab: f32,
    },
    Horizontal {
        grab: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Opening,
    Ready,
    /// The file cannot be shown; `changed` when another program altered it.
    Failed {
        error: String,
        changed: bool,
    },
    /// The tab of a chart, which is not drawn.
    Chart,
}

pub struct SheetWindow {
    path: PathBuf,
    kind: Sheets,
    /// Comma or tab separated text, which the text editor can also show.
    delimited: bool,
    size_on_disk: u64,
    viewer: Viewer,
    worker: Worker,
    /// Counts the sheets shown, so late answers about another are dropped.
    epoch: u64,
    tabs: Vec<Tab>,
    /// Sheets the file hides, which have no tab.
    hidden: usize,
    unshown: Option<Unshown>,
    /// The file breaks off after the rows shown.
    cut: bool,
    tabs_id: Id,
    /// Offset, width and full width of the strip of tabs.
    tabs_at: (f32, f32, f32),
    card: Option<Card>,
    /// The cell the card goes to next, while it is read.
    card_next: Option<((Row, Column), Cancel)>,
    export_menu: bool,
    exporting: Option<f32>,
    export: Cancel,
    active: usize,
    phase: Phase,
    drag: Option<Drag>,
    hits: Hits,
    query: String,
    searching: bool,
    search_id: u64,
    search_field: Id,
    goto_field: Id,
    goto_input: Option<String>,
    read: Cancel,
    find: Cancel,
    copy: Cancel,
    copy_id: u64,
    edge: Cancel,
    edge_id: u64,
    edge_extends: bool,
    /// The way the view last moved, to read ahead on that side.
    heading: (i8, i8),
    sums: Option<model::Sums>,
    notice: Option<String>,
    effects: Vec<Effect>,
    fullscreen: bool,
    pointer_inside: bool,
    overflow_open: bool,
    search_in_more: StdCell<bool>,
    switched: u64,
    jumped: (u64, Row, Column),
    /// A cell to keep in view while the rows around it are read, as their
    /// heights move it; with the tries left.
    keep_in_view: Option<(Row, Column, u8)>,
    /// When the view last moved under the pointer or the keys.
    scrolled_at: Option<Instant>,
    /// 0 to 1: columns growing to fit what was read.
    growth: Option<Spring>,
    bench: Option<bench::Bench>,
}

impl Drop for SheetWindow {
    fn drop(&mut self) {
        for cancel in [&self.read, &self.find, &self.copy, &self.edge, &self.export] {
            cancel.cancel();
        }
    }
}

impl SheetWindow {
    pub fn open(path: PathBuf, kind: Sheets) -> (Self, Task<Message>) {
        let (worker, events) = Worker::start();
        worker.send(Command::Open {
            epoch: 1,
            path: path.clone(),
            kind,
        });
        let size_on_disk = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
        let window = Self {
            path,
            kind,
            delimited: matches!(kind, Sheets::Csv | Sheets::Tsv),
            size_on_disk,
            viewer: Viewer::new(),
            worker,
            epoch: 1,
            tabs: Vec::new(),
            hidden: 0,
            unshown: None,
            cut: false,
            tabs_id: Id::unique(),
            tabs_at: (0.0, 0.0, 0.0),
            card: None,
            card_next: None,
            export_menu: false,
            exporting: None,
            export: Cancel::default(),
            active: 0,
            phase: Phase::Opening,
            drag: None,
            hits: Hits::default(),
            query: String::new(),
            searching: false,
            search_id: 0,
            search_field: Id::unique(),
            goto_field: Id::unique(),
            goto_input: None,
            read: Cancel::default(),
            find: Cancel::default(),
            copy: Cancel::default(),
            copy_id: 0,
            edge: Cancel::default(),
            edge_id: 0,
            edge_extends: false,
            heading: (1, 1),
            sums: None,
            notice: None,
            effects: Vec::new(),
            fullscreen: false,
            pointer_inside: true,
            overflow_open: false,
            search_in_more: StdCell::new(false),
            switched: 0,
            jumped: (0, 0, 0),
            keep_in_view: None,
            scrolled_at: None,
            growth: None,
            bench: bench::Bench::from_env(),
        };
        (window, Task::run(events, Message::Worker))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice.as_deref() == Some(text) {
            self.notice = None;
        }
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn zoom_percent(&self) -> i64 {
        (self.viewer.scale() * 100.0).round() as i64
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Worker(event) => return self.heard(event),
            Message::Input(input) => return self.input(input),
            Message::ZoomIn => self.zoom_to(self.viewer.zoom + 1),
            Message::ZoomOut => self.zoom_to(self.viewer.zoom.saturating_sub(1)),
            Message::ActualSize => self.zoom_to(model::NORMAL_ZOOM),
            Message::Overflow(open) => self.overflow_open = open,
            Message::SearchChanged(query) => self.search(query),
            Message::NextMatch => self.step_match(1),
            Message::PreviousMatch => self.step_match(-1),
            Message::GoToChanged(input) => self.goto_input = Some(input),
            Message::GoToSubmitted => {
                let input = self.goto_input.take().unwrap_or_default();
                self.go_to(&input);
                return iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
            }
            Message::SelectSheet(index) => return self.use_sheet(index),
            Message::TabsMoved(offset, width, full) => {
                let resized = self.tabs_at.1 != width || self.tabs_at.2 != full;
                self.tabs_at = (offset, width, full);
                if resized {
                    return self.show_tab();
                }
            }
            Message::TabsWheel(delta) => {
                let x = match delta {
                    iced::mouse::ScrollDelta::Lines { x, y } => (x + y) * -60.0,
                    iced::mouse::ScrollDelta::Pixels { x, y } => -(x + y),
                };
                return operation::scroll_by(
                    self.tabs_id.clone(),
                    operation::AbsoluteOffset { x, y: 0.0 },
                );
            }
            Message::CloseCard => self.close_card(),
            Message::CopyCard => {
                if let Some(card) = &self.card {
                    return iced::clipboard::write(card.whole().to_owned());
                }
            }
            Message::CardAction(part, action) => {
                if let Some(card) = &mut self.card {
                    card.perform(part, action);
                }
            }
            Message::ExportMenu(open) => self.export_menu = open,
            Message::Export => {
                self.export_menu = false;
                return self.ask_export();
            }
            Message::ExportTo(epoch, target) => self.export_to(epoch, target),
            Message::OpenAsText => {
                if self.delimited && self.size_on_disk <= LARGEST_TEXT {
                    self.effects.push(Effect::OpenAsText(self.path.clone()));
                }
            }
            Message::Reload => self.reload(),
            Message::DismissNotice => self.notice = None,
            // The app handles these.
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow => {}
        }
        Task::none()
    }

    fn zoom_to(&mut self, zoom: usize) {
        self.viewer.zoom = zoom.min(ZOOMS.len() - 1);
        self.viewer.clamp();
        self.request_blocks();
    }

    fn reload(&mut self) {
        self.phase = Phase::Opening;
        self.tabs.clear();
        self.active = 0;
        self.epoch += 1;
        self.leave_sheet();
        self.hits = Hits::default();
        self.worker.send(Command::Open {
            epoch: self.epoch,
            path: self.path.clone(),
            kind: self.kind,
        });
    }

    /// Forgets what was shown of a sheet.
    fn leave_sheet(&mut self) {
        self.read.cancel();
        self.export.cancel();
        self.exporting = None;
        self.close_card();
        self.unshown = None;
        self.cut = false;
        self.growth = None;
        self.scrolled_at = None;
        self.sums = None;
        self.drag = None;
        self.viewer.reset();
    }

    fn use_sheet(&mut self, index: usize) -> Task<Message> {
        let Some(tab) = self.tabs.get(index) else {
            return Task::none();
        };
        if index == self.active && matches!(self.phase, Phase::Ready | Phase::Chart) {
            return Task::none();
        }
        self.active = index;
        self.epoch += 1;
        self.switched += 1;
        if tab.cells {
            // The grid stays on screen, empty, until the sheet is open.
            if matches!(self.phase, Phase::Failed { .. } | Phase::Chart) {
                self.phase = Phase::Opening;
            }
            self.worker.send(Command::Use {
                epoch: self.epoch,
                index,
            });
        } else {
            self.phase = Phase::Chart;
        }
        self.leave_sheet();
        self.start_find();
        self.show_tab()
    }

    /// Scrolls the strip so that the active tab is whole, with a little of
    /// its neighbor.
    fn show_tab(&self) -> Task<Message> {
        let (offset, width, full) = self.tabs_at;
        if full <= width || width <= 0.0 {
            return Task::none();
        }
        // The buttons are as wide as their names and a margin.
        let sizes = self
            .tabs
            .iter()
            .map(|tab| ui::font::measure(&tab.name, Type::LabelLarge) + 2.0 * TAB_SIDE);
        let (mut before, mut own, mut total) = (0.0, 0.0, 0.0f32);
        for (at, size) in sizes.enumerate() {
            if at < self.active {
                before += size;
            } else if at == self.active {
                own = size;
            }
            total += size;
        }
        let scale = full / total.max(1.0);
        let start = before * scale - TAB_FADE * 1.5;
        let end = (before + own) * scale + TAB_FADE * 1.5;
        let x = if start < offset {
            start
        } else if end > offset + width {
            end - width
        } else {
            return Task::none();
        };
        operation::scroll_to(
            self.tabs_id.clone(),
            operation::AbsoluteOffset {
                x: x.clamp(0.0, full - width),
                y: 0.0,
            },
        )
    }

    // The card with one cell in full.

    fn open_card(&mut self) {
        let place = self.viewer.selection.active;
        let known = self.viewer.cache.text(place.0, place.1).unwrap_or_default();
        self.card = Some(Card::new(place, known));
        self.ask_detail(place);
        self.fit_card();
    }

    fn close_card(&mut self) {
        self.card = None;
        if let Some((_, read)) = self.card_next.take() {
            read.cancel();
        }
        self.viewer.covered = 0.0;
        self.viewer.clamp();
    }

    fn ask_detail(&mut self, place: (Row, Column)) {
        if let Some((_, read)) = self.card_next.take() {
            read.cancel();
        }
        let cancel = Cancel::default();
        self.card_next = Some((place, cancel.clone()));
        self.worker.send(Command::Detail {
            epoch: self.epoch,
            place,
            cancel,
        });
    }

    /// Keeps the cell in view above the card, whose height goes by its text.
    fn fit_card(&mut self) {
        if let Some(card) = &self.card {
            self.viewer.covered = card.height(self.viewer.size);
            let (row, column) = card.place;
            self.viewer.reveal(row, column);
            self.request_blocks();
        }
    }

    fn detailed(&mut self, place: (Row, Column), detail: Result<prev_sheet::Detail, String>) {
        let awaited = self
            .card_next
            .as_ref()
            .is_some_and(|(next, _)| *next == place);
        if self.card.is_none() || !awaited {
            return;
        }
        self.card_next = None;
        match detail {
            Ok(detail) => {
                if self.card.as_ref().is_none_or(|card| card.place != place) {
                    self.card = Some(Card::new(place, &detail.text));
                }
                if let Some(card) = &mut self.card {
                    card.fill(detail);
                }
            }
            Err(error) => {
                let known = self.viewer.cache.text(place.0, place.1).unwrap_or_default();
                self.card = Some(Card::new(place, known));
                self.notice = Some(error);
            }
        }
        self.fit_card();
    }

    /// What the column of a cell is called.
    fn column_title(&self, column: Column) -> String {
        let viewer = &self.viewer;
        let field = viewer.layout.fields.get(column as usize);
        let named = || viewer.cache.text(0, column).filter(|_| viewer.named());
        field
            .map(|field| field.name.as_str())
            .or_else(named)
            .filter(|name| !name.trim().is_empty())
            .map_or_else(
                || text::column_name(column),
                |name| text::one_line(name).into_owned(),
            )
    }

    // Exporting.

    fn ask_export(&mut self) -> Task<Message> {
        if self.phase != Phase::Ready || self.exporting.is_some() {
            return Task::none();
        }
        let stem = self
            .path
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        let name = match self.tabs.get(self.active) {
            Some(tab) if self.tabs.len() > 1 => {
                // Not every sign of a sheet's name may be in a file's.
                let sheet = tab
                    .name
                    .replace(|c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c), "_");
                format!("{stem} - {sheet}")
            }
            _ if self.delimited => crate::fl!("pages-export-file-name", name = stem),
            _ => stem,
        };
        let epoch = self.epoch;
        Task::perform(
            crate::dialog::save_file(crate::fl!("export-title"), format!("{name}.csv")),
            move |target| Message::ExportTo(epoch, target),
        )
    }

    fn export_to(&mut self, epoch: u64, target: Result<Option<PathBuf>, String>) {
        let target = match target {
            Ok(Some(target)) if epoch == self.epoch => target,
            Ok(_) => return,
            Err(error) => {
                self.notice = Some(crate::fl!("pages-export-failed", error = error));
                return;
            }
        };
        self.export.cancel();
        self.export = Cancel::default();
        self.exporting = Some(0.0);
        self.worker.send(Command::Export {
            epoch,
            source: self.path.clone(),
            target,
            cancel: self.export.clone(),
        });
    }

    fn exported(&mut self, target: &Path, result: Result<(), export::Failure>) {
        self.exporting = None;
        let failed = |error: String| crate::fl!("pages-export-failed", error = error);
        self.notice = match result {
            Ok(()) => Some(crate::fl!(
                "pages-export-done",
                name = target
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
            )),
            Err(export::Failure::Cancelled) => None,
            Err(export::Failure::SameFile) => Some(failed(crate::fl!("sheet-export-same-file"))),
            Err(export::Failure::TooLong) => Some(failed(crate::fl!("sheet-export-too-long"))),
            Err(export::Failure::Other(error)) => Some(failed(error)),
        };
    }

    // What the worker says.

    fn heard(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Workbook {
                tabs,
                hidden,
                first,
            } => {
                if tabs.get(first).is_some_and(|tab| !tab.cells) {
                    self.phase = Phase::Chart;
                }
                self.tabs = tabs;
                self.hidden = hidden;
                self.active = first;
            }
            Event::Ready {
                epoch,
                shape,
                layout,
            } if epoch == self.epoch => {
                self.phase = Phase::Ready;
                self.viewer.shape = shape;
                self.viewer.set_layout(layout);
                let first = self.viewer.first_row();
                self.viewer.select_cell(first, 0);
                self.viewer.clamp();
                self.request_blocks();
                self.start_find();
            }
            Event::Shape {
                epoch,
                shape,
                layout,
            } if epoch == self.epoch => {
                self.viewer.shape = shape;
                if let Some(layout) = layout {
                    self.viewer.set_layout(layout);
                }
                self.viewer.clamp();
                self.request_blocks();
            }
            Event::Mapped {
                epoch,
                unshown,
                cut,
            } if epoch == self.epoch => {
                self.unshown = unshown;
                self.cut = cut;
            }
            Event::Detail {
                epoch,
                place,
                detail,
            } if epoch == self.epoch => self.detailed(place, detail),
            Event::Exporting(share) => {
                if self.exporting.is_some() {
                    self.exporting = Some(share);
                }
            }
            Event::Exported { target, result } => self.exported(&target, result),
            Event::Block {
                epoch,
                key,
                block,
                styles,
            } if epoch == self.epoch => {
                for (id, style) in styles {
                    self.viewer
                        .styles
                        .insert(id, Arc::new(Resolved::new(style)));
                }
                self.measure(key, &block);
                let focus = Key::of(self.viewer.anchor.row, self.viewer.anchor.column);
                self.viewer.cache.insert(key, block, focus);
                // Row heights read since the last screen change where the last one starts.
                self.viewer.clamp();
                self.keep_cell_in_view();
                if self.sums.is_none() && self.viewer.area().cells() > 1 {
                    self.sums = self.viewer.sums();
                }
                self.request_blocks();
            }
            Event::Hits { epoch, id, hits } if epoch == self.epoch && id == self.search_id => {
                let first = self.hits.list.is_empty();
                let sorted = hits
                    .first()
                    .zip(self.hits.list.last())
                    .is_none_or(|(next, last)| next > last);
                self.hits.list.extend(hits);
                if !sorted {
                    self.hits.list.sort_unstable();
                    self.hits.list.dedup();
                }
                if first && self.hits.current.is_none() && !self.hits.list.is_empty() {
                    self.jump_to_hit(0);
                }
            }
            Event::Searched { epoch, id } if epoch == self.epoch && id == self.search_id => {
                self.searching = false;
            }
            Event::Copied { epoch, id, result } if epoch == self.epoch && id == self.copy_id => {
                return match result {
                    Ok(text) => iced::clipboard::write(text),
                    Err(CopyFailure::TooMuch) => {
                        self.notice = Some(crate::fl!(
                            "sheet-copy-too-much",
                            limit = text::grouped(worker::COPY_CELLS)
                        ));
                        Task::none()
                    }
                    Err(CopyFailure::Failed(error)) => {
                        self.notice = Some(crate::fl!("sheet-copy-failed", error = error));
                        Task::none()
                    }
                };
            }
            Event::Edge { epoch, id, target } if epoch == self.epoch && id == self.edge_id => {
                let extend = self.edge_extends;
                self.viewer.move_to(target.0, target.1, extend);
                self.after_move();
            }
            Event::Failed {
                epoch,
                changed,
                error,
            } if epoch == self.epoch => {
                self.phase = Phase::Failed { error, changed };
            }
            _ => {}
        }
        Task::none()
    }

    /// Takes the width of each column of a block that has not been seen, and
    /// the room its numbers and dates need.
    fn measure(&mut self, key: Key, block: &prev_sheet::Block) {
        let frame = self.viewer.frame();
        let resting =
            self.drag.is_none() && self.scrolled_at.is_none_or(|moved| moved.elapsed() >= REST);
        let mut needs: std::collections::HashMap<Column, f32> = std::collections::HashMap::new();
        for cell in block.cells() {
            if cell.kind == prev_sheet::Kind::Number {
                let style = self.viewer.style(cell.style);
                let size = model::TEXT_SIZE * style.scale;
                let width = text::width(block.text(cell), size, style.style.bold);
                let need = needs.entry(cell.column).or_insert(0.0);
                *need = need.max(width);
            }
        }
        let columns = key.columns(self.viewer.columns());
        let mut widest: std::collections::HashMap<Column, f32> = std::collections::HashMap::new();
        let runs_on = self.viewer.widths.has_usual();
        for (at, cell) in block.cells().iter().enumerate() {
            if self.viewer.widths.is_measured(cell.column) {
                continue;
            }
            let beside =
                |next: &&prev_sheet::Cell| next.row == cell.row && next.column == cell.column + 1;
            if runs_on
                && !block
                    .cells()
                    .get(at + 1)
                    .filter(beside)
                    .is_some_and(|next| !block.text(next).is_empty())
            {
                continue;
            }
            let style = self.viewer.style(cell.style);
            let size = model::TEXT_SIZE * style.scale;
            let width = text::width(block.text(cell), size, style.style.bold);
            let slot = widest.entry(cell.column).or_insert(0.0);
            *slot = slot.max(width);
        }
        // A dataset's names are not in a row, and need their room too.
        for column in columns.clone() {
            if let Some(field) = self.viewer.layout.fields.get(column as usize)
                && !self.viewer.widths.is_measured(column)
            {
                let name = text::one_line(&field.name);
                let width = text::width(&name, model::TEXT_SIZE, true);
                let slot = widest.entry(column).or_insert(0.0);
                *slot = slot.max(width);
            }
        }
        for column in columns {
            match widest.get(&column) {
                Some(width) => self.viewer.widths.measure(column, *width),
                None => self.viewer.widths.mark_measured(column),
            }
        }
        for (column, width) in needs {
            let now = resting || frame.column(column).is_none();
            self.viewer.widths.require(column, width, now);
        }
    }

    // What is read.

    /// Asks the worker for the blocks the screen needs, those it will need
    /// soon in the direction of travel, and nothing it has already.
    fn request_blocks(&mut self) {
        if self.phase != Phase::Ready || self.viewer.columns() == 0 {
            return;
        }
        let wanted = self.wanted();
        let Some(keys) = self.viewer.cache.missing_of(&wanted) else {
            return;
        };
        self.read.cancel();
        self.read = Cancel::default();
        if keys.is_empty() {
            return;
        }
        self.worker.send(Command::Read(ReadRequest {
            epoch: self.epoch,
            keys,
            spare: self.viewer.cache.take_spare(),
            cancel: self.read.clone(),
        }));
    }

    fn wanted(&self) -> Vec<Key> {
        let viewer = &self.viewer;
        let frame = viewer.frame();
        let bands_of = |slots: &[model::Slot<Column>]| -> BTreeSet<u32> {
            slots.iter().map(|slot| slot.index / cache::BAND).collect()
        };
        let visible_bands = bands_of(&frame.columns);
        let frozen_bands = bands_of(&frame.columns[..frame.frozen_columns]);
        let scrolling: Vec<u64> = frame.rows[frame.frozen_rows..]
            .iter()
            .map(|slot| slot.index / cache::ROW_BLOCK)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let last_block = viewer.rows().saturating_sub(1) / cache::ROW_BLOCK;
        // The names above the columns are in the first row, wherever the
        // view is.
        let names = visible_bands
            .iter()
            .filter(|_| viewer.named())
            .map(|band| Key {
                block: 0,
                band: *band,
            });
        let (Some(first), Some(last)) = (scrolling.first().copied(), scrolling.last().copied())
        else {
            let mut keys: Vec<Key> = names.collect();
            for row in &frame.rows {
                for band in &visible_bands {
                    keys.push(Key {
                        block: row.index / cache::ROW_BLOCK,
                        band: *band,
                    });
                }
            }
            return keys;
        };

        let mut keys: Vec<Key> = names.collect();
        let mut push = |key: Key| {
            if !keys.contains(&key) {
                keys.push(key);
            }
        };
        // What is on screen, the frozen rows first, then from the top.
        for slot in &frame.rows[..frame.frozen_rows] {
            for band in &visible_bands {
                push(Key {
                    block: slot.index / cache::ROW_BLOCK,
                    band: *band,
                });
            }
        }
        for block in &scrolling {
            for band in &visible_bands {
                push(Key {
                    block: *block,
                    band: *band,
                });
            }
            for band in &frozen_bands {
                push(Key {
                    block: *block,
                    band: *band,
                });
            }
        }
        // Near the end the last rows are read too, as their heights say where
        // the last screen starts.
        if last_block.saturating_sub(last) <= 3 {
            for band in &visible_bands {
                push(Key {
                    block: last_block,
                    band: *band,
                });
            }
        }
        // Then what the view is heading for.
        let ahead = |from: u64, toward: i8, count: u64| -> Vec<u64> {
            (1..=count)
                .filter_map(|step| {
                    if toward >= 0 {
                        Some(from + step).filter(|block| *block <= last_block)
                    } else {
                        from.checked_sub(step)
                    }
                })
                .collect()
        };
        let edge = if self.heading.1 >= 0 { last } else { first };
        for block in ahead(edge, self.heading.1, 3).into_iter().chain(ahead(
            if self.heading.1 >= 0 { first } else { last },
            -self.heading.1,
            1,
        )) {
            for band in &visible_bands {
                push(Key { block, band: *band });
            }
        }
        if viewer.columns() > cache::BAND {
            let widest = visible_bands.iter().copied().max().unwrap_or(0);
            let narrowest = visible_bands.iter().copied().min().unwrap_or(0);
            let band = if self.heading.0 >= 0 {
                widest + 1
            } else {
                narrowest.wrapping_sub(1)
            };
            if band.saturating_mul(cache::BAND) < viewer.columns() {
                for block in &scrolling {
                    push(Key {
                        block: *block,
                        band,
                    });
                }
            }
        }
        // Merged cells show the text of their first cell, wherever it is.
        let (first_row, last_row) = (first * cache::ROW_BLOCK, (last + 1) * cache::ROW_BLOCK);
        let widest_column = visible_bands.iter().copied().max().unwrap_or(0);
        for merged in viewer
            .merged
            .touching(first_row..last_row, 0..(widest_column + 1) * cache::BAND)
        {
            push(Key::of(merged.row, merged.column));
        }
        keys
    }

    // What the pointer and the keys do.

    fn input(&mut self, input: Input) -> Task<Message> {
        match input {
            Input::Resized(size) => {
                self.viewer.size = size;
                self.viewer.clamp();
                self.fit_card();
                self.request_blocks();
            }
            Input::Wheel { dx, dy } => {
                self.scrolled(dx, dy);
            }
            Input::Press {
                point,
                shift,
                command,
                clicks,
            } => self.press(point, shift, command, clicks),
            Input::Move(point) => self.pointer_moved(point),
            Input::Tick(point) => self.keep_scrolling(point),
            Input::Release => self.drag = None,
            Input::Frame(now) => self.frame(now),
        }
        Task::none()
    }

    fn frame(&mut self, now: std::time::Instant) {
        let step = self.bench.as_mut().map(|bench| bench.frame(now));
        match step {
            None | Some(bench::Step::Wait) => self.widen(now),
            Some(bench::Step::Wheel(dy)) => self.scrolled(0.0, dy * self.viewer.scale()),
            Some(bench::Step::Page) => {
                self.heading.1 = 1;
                let page = self.viewer.page_rows();
                self.viewer.step(page, 0, false);
                self.after_move();
            }
            Some(bench::Step::Drag(fraction)) => {
                self.heading.1 = 0;
                self.viewer.scroll_to_vertical_fraction(fraction);
                self.request_blocks();
            }
        }
    }

    /// Lets columns grow to fit the numbers met while scrolling, once the
    /// view rests.
    fn widen(&mut self, now: Instant) {
        if let Some(growth) = &mut self.growth {
            let moving = growth.advance(now);
            self.viewer.widths.grow_to(growth.value.clamp(0.0, 1.0));
            if !moving {
                self.growth = None;
                self.viewer.widths.finish_growing();
                self.viewer.clamp();
                self.request_blocks();
            }
        } else if self.viewer.widths.has_wishes()
            && self.drag.is_none()
            && self
                .scrolled_at
                .is_none_or(|moved| now.saturating_duration_since(moved) >= REST)
        {
            self.viewer.widths.start_growing();
            let mut growth = Spring::new(0.0, Motion::DEFAULT_SPATIAL).precision(0.004);
            growth.go_to(1.0);
            self.growth = Some(growth);
        }
    }

    fn scrolled(&mut self, dx: f32, dy: f32) {
        self.scrolled_at = Some(Instant::now());
        self.keep_in_view = None;
        if dy != 0.0 {
            self.heading.1 = if dy > 0.0 { 1 } else { -1 };
        }
        if dx != 0.0 {
            self.heading.0 = if dx > 0.0 { 1 } else { -1 };
        }
        self.viewer.scroll_by(dx, dy);
        self.request_blocks();
    }

    fn frame_and_bars(&self) -> (model::Frame, widget::Bars) {
        let frame = self.viewer.frame();
        let bars = widget::bars(&self.viewer, &frame, self.viewer.size);
        (frame, bars)
    }

    fn press(&mut self, point: Point, shift: bool, command: bool, clicks: u8) {
        let (frame, bars) = self.frame_and_bars();
        let viewer = &mut self.viewer;
        let (last_row, last_column) = (
            viewer.rows().saturating_sub(1),
            viewer.columns().saturating_sub(1),
        );
        match widget::locate(&frame, &bars, point) {
            Spot::Vertical { thumb } => {
                let Some(bar) = bars.vertical else { return };
                if thumb {
                    self.drag = Some(Drag::Vertical {
                        grab: point.y - bar.thumb.y,
                    });
                } else {
                    let page = frame.size.height - frame.scroll_top;
                    let direction = if point.y < bar.thumb.y { -1.0 } else { 1.0 };
                    self.heading.1 = direction as i8;
                    viewer.scroll_by(0.0, direction * page);
                }
            }
            Spot::Horizontal { thumb } => {
                let Some(bar) = bars.horizontal else { return };
                if thumb {
                    self.drag = Some(Drag::Horizontal {
                        grab: point.x - bar.thumb.x,
                    });
                } else {
                    let page = frame.size.width - frame.scroll_left;
                    let direction = if point.x < bar.thumb.x { -1.0 } else { 1.0 };
                    self.heading.0 = direction as i8;
                    viewer.scroll_by(direction * page, 0.0);
                }
            }
            Spot::Corner => {
                viewer.selection = Selection {
                    anchor: (0, 0),
                    active: (last_row, last_column),
                    extent: Extent::All,
                };
            }
            Spot::ColumnEdge(column) => {
                if clicks >= 2 {
                    self.fit_column(column);
                } else {
                    self.drag = Some(Drag::Resize {
                        column,
                        from: point.x,
                        width: viewer.widths.get(column),
                    });
                }
            }
            Spot::ColumnName(column) => {
                let anchor = if shift && viewer.selection.extent == Extent::Columns {
                    viewer.selection.anchor.1
                } else {
                    column
                };
                viewer.selection = Selection {
                    anchor: (0, anchor),
                    active: (0, column),
                    extent: Extent::Columns,
                };
                self.drag = Some(Drag::Select(Extent::Columns));
            }
            Spot::RowNumber(row) => {
                let anchor = if shift && viewer.selection.extent == Extent::Rows {
                    viewer.selection.anchor.0
                } else {
                    row
                };
                viewer.selection = Selection {
                    anchor: (anchor, 0),
                    active: (row, 0),
                    extent: Extent::Rows,
                };
                self.drag = Some(Drag::Select(Extent::Rows));
            }
            Spot::Cell(row, column) => {
                if shift {
                    viewer.selection.active = (row, column);
                    viewer.selection.extent = Extent::Cells;
                } else if clicks >= 2 {
                    self.open_card();
                    return;
                } else {
                    // Ctrl keeps its place for a second range; one is held.
                    let _ = command;
                    viewer.select_cell(row, column);
                }
                self.drag = Some(Drag::Select(Extent::Cells));
            }
            Spot::Outside => {}
        }
        self.after_move();
    }

    fn pointer_moved(&mut self, point: Point) {
        let Some(drag) = self.drag else { return };
        let (frame, bars) = self.frame_and_bars();
        match drag {
            Drag::Select(extent) => self.extend_to(&frame, point, extent),
            Drag::Resize {
                column,
                from,
                width,
            } => {
                let scale = self.viewer.scale();
                self.viewer
                    .widths
                    .set(column, width + (point.x - from) / scale);
                self.viewer.clamp();
            }
            Drag::Vertical { grab } => {
                self.keep_in_view = None;
                let Some(bar) = bars.vertical else { return };
                let room = (bar.track.height - bar.thumb.height).max(1.0);
                let fraction = f64::from((point.y - grab - bar.track.y) / room);
                self.viewer.scroll_to_vertical_fraction(fraction);
                self.heading.1 = 0;
            }
            Drag::Horizontal { grab } => {
                let Some(bar) = bars.horizontal else { return };
                let room = (bar.track.width - bar.thumb.width).max(1.0);
                let fraction = f64::from((point.x - grab - bar.track.x) / room);
                self.viewer.scroll_to_horizontal_fraction(fraction);
                self.heading.0 = 0;
            }
        }
        self.request_blocks();
    }

    /// Reaches the cell, row or column nearest the pointer with the selection.
    fn extend_to(&mut self, frame: &model::Frame, point: Point, extent: Extent) {
        let row = frame.nearest_row(point.y);
        let column = frame.nearest_column(point.x);
        let viewer = &mut self.viewer;
        match extent {
            Extent::Cells => {
                if let (Some(row), Some(column)) = (row, column) {
                    viewer.selection.active = (row, column);
                }
            }
            Extent::Rows => {
                if let Some(row) = row {
                    viewer.selection.active = (row, 0);
                }
            }
            Extent::Columns => {
                if let Some(column) = column {
                    viewer.selection.active = (0, column);
                }
            }
            Extent::All => {}
        }
        self.after_move();
    }

    /// The button is down with the pointer outside the cells: scroll on.
    fn keep_scrolling(&mut self, point: Point) {
        let Some(Drag::Select(extent)) = self.drag else {
            return;
        };
        let frame = self.viewer.frame();
        let over = |value: f32, low: f32, high: f32| {
            if value < low {
                value - low
            } else if value > high {
                value - high
            } else {
                0.0
            }
        };
        let step = |overshoot: f32| (overshoot * 0.3).clamp(-48.0, 48.0);
        let dy = if extent == Extent::Columns {
            0.0
        } else {
            step(over(point.y, frame.scroll_top, frame.size.height))
        };
        let dx = if extent == Extent::Rows {
            0.0
        } else {
            step(over(point.x, frame.scroll_left, frame.size.width))
        };
        if dx != 0.0 || dy != 0.0 {
            self.scrolled(dx, dy);
            let frame = self.viewer.frame();
            self.extend_to(&frame, point, extent);
        }
    }

    fn fit_column(&mut self, column: Column) {
        let viewer = &self.viewer;
        let frame = viewer.frame();
        let size = model::TEXT_SIZE;
        let mut widest = 0.0f32;
        for slot in &frame.rows {
            if let Some((block, cell)) = viewer.cache.cell(slot.index, column) {
                let style = viewer.style(cell.style);
                let width = text::width(
                    &text::one_line(block.text(cell)),
                    size * style.scale,
                    style.style.bold,
                );
                widest = widest.max(width);
            }
        }
        let width = (widest + model::PAD * 2.0 + 2.0).max(model::MIN_WIDTH * 2.0);
        self.viewer.widths.set(column, width);
        self.viewer.clamp();
    }

    fn after_move(&mut self) {
        let (row, column) = self.viewer.selection.active;
        self.keep_in_view = Some((row, column, 8));
        self.sums = if self.viewer.area().cells() > 1 {
            self.viewer.sums()
        } else {
            None
        };
        self.goto_input = None;
        let place = self.viewer.selection.active;
        let awaited = self.card_next.as_ref().map(|(next, _)| *next);
        if let Some(card) = &self.card
            && awaited.unwrap_or(card.place) != place
        {
            self.ask_detail(place);
        }
        self.request_blocks();
    }

    /// Arrows, paging and the keys no shortcut has taken.
    pub fn key(
        &mut self,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<Task<Message>> {
        use iced::keyboard::Key;
        use iced::keyboard::key::Named;
        let extend = modifiers.shift();
        let command = modifiers.command();
        // Along the tabs, also from one that has no cells.
        if let Key::Named(named @ (Named::PageUp | Named::PageDown)) = key
            && command
            && !extend
        {
            let count = self.tabs.len();
            if count < 2 {
                return Some(Task::none());
            }
            let step = if *named == Named::PageDown {
                1
            } else {
                count - 1
            };
            return Some(self.use_sheet((self.active + step) % count));
        }
        if self.phase != Phase::Ready {
            return None;
        }
        let page = self.viewer.page_rows();
        let (last_row, last_column) = (
            self.viewer.rows().saturating_sub(1),
            self.viewer.columns().saturating_sub(1),
        );
        let (row, column) = self.viewer.selection.active;
        let named = match key {
            Key::Named(named) => *named,
            Key::Character(character) if command && character.as_str() == " " => {
                self.select_column(column);
                return Some(Task::none());
            }
            _ => return None,
        };
        match named {
            Named::ArrowUp | Named::ArrowDown | Named::ArrowLeft | Named::ArrowRight => {
                let direction = match named {
                    Named::ArrowUp => Direction::Up,
                    Named::ArrowDown => Direction::Down,
                    Named::ArrowLeft => Direction::Left,
                    _ => Direction::Right,
                };
                if command {
                    self.jump_along(direction, extend);
                } else {
                    let (rows, columns) = match direction {
                        Direction::Up => (-1, 0),
                        Direction::Down => (1, 0),
                        Direction::Left => (0, -1),
                        Direction::Right => (0, 1),
                    };
                    self.heading = (columns as i8, rows as i8);
                    self.viewer.step(rows, columns, extend);
                    self.after_move();
                }
            }
            Named::PageUp => {
                self.scrolled_at = Some(Instant::now());
                self.heading.1 = -1;
                self.viewer.step(-page, 0, extend);
                self.after_move();
            }
            Named::PageDown => {
                self.scrolled_at = Some(Instant::now());
                self.heading.1 = 1;
                self.viewer.step(page, 0, extend);
                self.after_move();
            }
            Named::Home if command => {
                self.viewer.move_to(0, 0, extend);
                self.after_move();
            }
            Named::End if command => {
                self.viewer.move_to(last_row, last_column, extend);
                self.after_move();
            }
            Named::Home => {
                self.viewer.move_to(row, 0, extend);
                self.after_move();
            }
            Named::End => {
                self.viewer.move_to(row, last_column, extend);
                self.after_move();
            }
            Named::Space if extend => {
                self.select_row(row);
            }
            Named::Enter | Named::Space if !command => {
                if self.card.is_some() {
                    self.close_card();
                } else {
                    self.open_card();
                }
            }
            _ => return None,
        }
        Some(Task::none())
    }

    /// Brings the cell a move went to into view again if the heights read
    /// since put it out of it.
    fn keep_cell_in_view(&mut self) {
        let Some((row, column, tries)) = self.keep_in_view else {
            return;
        };
        let frame = self.viewer.frame();
        let seen = frame
            .row(row)
            .is_some_and(|slot| slot.end() <= frame.size.height - self.viewer.covered);
        if seen || tries == 0 {
            self.keep_in_view = None;
            return;
        }
        self.keep_in_view = Some((row, column, tries - 1));
        self.viewer.reveal(row, column);
    }

    fn select_row(&mut self, row: Row) {
        self.viewer.selection = Selection {
            anchor: (row, 0),
            active: (row, 0),
            extent: Extent::Rows,
        };
        self.after_move();
    }

    fn select_column(&mut self, column: Column) {
        self.viewer.selection = Selection {
            anchor: (0, column),
            active: (0, column),
            extent: Extent::Columns,
        };
        self.after_move();
    }

    /// Ctrl+arrow: along the data to its end, looking a bounded way.
    fn jump_along(&mut self, direction: Direction, extend: bool) {
        self.edge.cancel();
        self.edge = Cancel::default();
        self.edge_id += 1;
        self.edge_extends = extend;
        self.worker.send(Command::Edge {
            epoch: self.epoch,
            id: self.edge_id,
            from: self.viewer.selection.active,
            direction,
            last: (
                self.viewer.rows().saturating_sub(1),
                self.viewer.columns().saturating_sub(1),
            ),
            cancel: self.edge.clone(),
        });
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if self.phase != Phase::Ready && action != Action::Escape {
            return None;
        }
        let task = match action {
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize | Action::ZoomToFit => self.update(Message::ActualSize),
            Action::Find => {
                if self.search_in_more.get() {
                    self.overflow_open = true;
                }
                operation::focus(self.search_field.clone())
            }
            Action::FindNext => self.update(Message::NextMatch),
            Action::FindPrevious => self.update(Message::PreviousMatch),
            Action::GoToPage => {
                self.goto_input = Some(String::new());
                Task::batch([
                    operation::focus(self.goto_field.clone()),
                    operation::select_all(self.goto_field.clone()),
                ])
            }
            Action::Export => self.ask_export(),
            Action::Copy if self.card.is_some() => self.update(Message::CopyCard),
            Action::Copy => {
                self.copy_selection();
                Task::none()
            }
            Action::SelectAll => {
                let (rows, columns) = (self.viewer.rows(), self.viewer.columns());
                self.viewer.selection = Selection {
                    anchor: (0, 0),
                    active: (rows.saturating_sub(1), columns.saturating_sub(1)),
                    extent: Extent::All,
                };
                self.after_move();
                Task::none()
            }
            Action::FirstPage => return self.key_named(iced::keyboard::key::Named::Home),
            Action::LastPage => return self.key_named(iced::keyboard::key::Named::End),
            Action::Escape if self.export_menu => self.update(Message::ExportMenu(false)),
            Action::Escape if self.overflow_open => self.update(Message::Overflow(false)),
            Action::Escape if self.goto_input.is_some() => {
                self.goto_input = None;
                iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                )
            }
            Action::Escape if self.card.is_some() => self.update(Message::CloseCard),
            Action::Escape if !self.query.is_empty() => {
                self.update(Message::SearchChanged(String::new()))
            }
            Action::Escape if self.exporting.is_some() => {
                self.export.cancel();
                Task::none()
            }
            _ => return None,
        };
        Some(task)
    }

    fn key_named(&mut self, named: iced::keyboard::key::Named) -> Option<Task<Message>> {
        self.key(
            &iced::keyboard::Key::Named(named),
            iced::keyboard::Modifiers::default(),
        )
    }

    fn copy_selection(&mut self) {
        let area = self.viewer.area();
        if area.cells() > worker::COPY_CELLS {
            self.notice = Some(crate::fl!(
                "sheet-copy-too-much",
                limit = text::grouped(worker::COPY_CELLS)
            ));
            return;
        }
        self.copy.cancel();
        self.copy = Cancel::default();
        self.copy_id += 1;
        self.worker.send(Command::Copy {
            epoch: self.epoch,
            id: self.copy_id,
            rows: area.top..area.bottom + 1,
            columns: area.left..area.right + 1,
            named: matches!(self.viewer.selection.extent, Extent::Columns | Extent::All),
            cancel: self.copy.clone(),
        });
    }

    // Search and go to.

    fn search(&mut self, query: String) {
        self.query = query;
        self.hits = Hits::default();
        self.start_find();
    }

    fn start_find(&mut self) {
        self.find.cancel();
        self.search_id += 1;
        self.hits = Hits::default();
        if self.query.trim().is_empty() || self.phase != Phase::Ready {
            self.searching = false;
            return;
        }
        self.find = Cancel::default();
        self.searching = true;
        self.worker.send(Command::Find {
            epoch: self.epoch,
            id: self.search_id,
            query: Query {
                text: self.query.clone(),
                match_case: false,
            },
            cancel: self.find.clone(),
        });
    }

    fn step_match(&mut self, by: isize) {
        let total = self.hits.list.len();
        if total == 0 {
            return;
        }
        let next = match self.hits.current {
            Some(current) => (current as isize + by).rem_euclid(total as isize) as usize,
            None => 0,
        };
        self.jump_to_hit(next);
    }

    fn jump_to_hit(&mut self, index: usize) {
        let Some(Hit { row, column }) = self.hits.list.get(index).copied() else {
            return;
        };
        self.hits.current = Some(index);
        self.viewer.select_cell(row, column);
        self.viewer.center_on(row, column);
        self.jumped = (self.jumped.0 + 1, row, column);
        self.after_move();
    }

    fn go_to(&mut self, input: &str) {
        let Some(target) = text::parse_target(input) else {
            return;
        };
        let (rows, columns) = (self.viewer.rows(), self.viewer.columns());
        let (row, column) = match target {
            text::Target::Row(row) => (row, self.viewer.selection.active.1),
            text::Target::Column(column) => (self.viewer.selection.active.0, column),
            text::Target::Cell(row, column) => (row, column),
        };
        let row = row.min(rows.saturating_sub(1));
        let column = column.min(columns.saturating_sub(1));
        self.viewer.select_cell(row, column);
        self.viewer.center_on(row, column);
        self.jumped = (self.jumped.0 + 1, row, column);
        self.after_move();
    }

    // What is shown.

    pub fn view(&self, _theme: &Theme) -> Element<'_, Message> {
        let body: Element<'_, Message> = match &self.phase {
            Phase::Failed { error, changed } => {
                let headline = if *changed {
                    crate::fl!("sheet-changed")
                } else {
                    crate::fl!("sheet-read-failed")
                };
                let supporting = if *changed {
                    crate::fl!("sheet-changed-detail")
                } else {
                    error.clone()
                };
                let message = component::empty_state(Icon::Error, headline, supporting);
                let reload = container(
                    button::button(Kind::Tonal, crate::fl!("sheet-reload"))
                        .on_press(Message::Reload),
                )
                .center_x(Fill)
                .padding(Padding::default().bottom(48));
                container(iced::widget::stack![
                    message,
                    container(reload).align_bottom(Fill)
                ])
                .width(Fill)
                .height(Fill)
                .style(style::surface)
                .into()
            }
            Phase::Chart => column![
                component::empty_state(
                    Icon::Image,
                    crate::fl!("sheet-chart"),
                    crate::fl!("sheet-chart-detail"),
                ),
                self.strip()
            ]
            .into(),
            _ => self.grid_view(),
        };
        let bars = component::window_bars(
            self.toolbar(),
            None,
            body,
            self.pointer_inside || self.overflow_open,
        );
        let page = container(bars)
            .width(Fill)
            .height(Fill)
            .style(style::surface);
        match &self.notice {
            Some(notice) => component::snackbar(page, notice, Message::DismissNotice),
            None => page.into(),
        }
    }

    fn grid_view(&self) -> Element<'_, Message> {
        let grid = Grid::new(&self.viewer, &self.hits, Message::Input, &label_for)
            .right_to_left(self.viewer.layout.right_to_left)
            .switched(self.switched)
            .jumped(self.jumped.0, self.jumped.1, self.jumped.2)
            .dragging_vertical(matches!(self.drag, Some(Drag::Vertical { .. })))
            .resizing(matches!(self.drag, Some(Drag::Resize { .. })))
            .moving(self.growth.is_some() || self.viewer.widths.has_wishes());
        let (top, _) = component::bar_insets(false);
        column![
            container(iced::widget::stack![Element::from(grid), self.card_view()])
                .padding(Padding::default().top(top))
                .height(Fill),
            self.strip()
        ]
        .into()
    }

    fn card_view(&self) -> Element<'_, Message> {
        let Some(card) = &self.card else {
            return space().into();
        };
        let (row, column) = card.place;
        let field = self.viewer.layout.fields.get(column as usize);
        let letters = text::column_name(column);
        let reference = format!("{letters}{}", row + 1);
        let title = self.column_title(column);
        let (name, reference) = if title == letters {
            (reference, None)
        } else {
            (title, Some(reference))
        };
        let naming = Naming {
            name,
            reference,
            kind: field.map_or_else(String::new, |field| field.kind.clone()),
        };
        container(card.view(
            self.viewer.size,
            naming,
            Message::CardAction,
            Message::CopyCard,
            Message::CloseCard,
        ))
        .clip(true)
        .into()
    }

    /// Under the grid: the sheets of a workbook, and a line of status.
    fn strip(&self) -> Element<'_, Message> {
        container(iced::widget::responsive(|size| self.strip_at(size.width)))
            .height(STRIP)
            .width(Fill)
            .style(style::surface_container_low)
            .into()
    }

    fn strip_at(&self, width: f32) -> Element<'_, Message> {
        let _fixed = ui::dir::fixed();
        let mut strip = iced::widget::row![].spacing(16).align_y(Center);
        strip = strip.push(if self.tabs.len() > 1 {
            self.tab_strip()
        } else {
            space().width(Fill).into()
        });
        if self.cut {
            strip = strip.push(
                ui::styled(crate::fl!("sheet-cut-off"), Type::LabelMedium)
                    .style(style::error_text)
                    .wrapping(iced::widget::text::Wrapping::None),
            );
        }
        if let Some(missing) = self.missing() {
            let mut note =
                iced::widget::row![ui::icon(Icon::Info, 16).style(style::on_surface_variant)]
                    .spacing(6)
                    .align_y(Center);
            // In a narrow window the words are in the tooltip alone.
            if width > 760.0 + ui::font::measure(&missing, Type::LabelMedium) {
                note = note.push(
                    ui::styled(missing.clone(), Type::LabelMedium)
                        .style(style::on_surface_variant)
                        .wrapping(iced::widget::text::Wrapping::None),
                );
            }
            strip = strip.push(component::tip_above(note, missing));
        }
        strip = strip.push(
            ui::styled(self.status(), Type::LabelMedium)
                .style(style::on_surface_variant)
                .wrapping(iced::widget::text::Wrapping::None),
        );
        container(strip)
            .padding([0, 12])
            .height(Fill)
            .align_y(Center)
            .into()
    }

    /// The tabs, fading out at an edge with more of them behind it.
    fn tab_strip(&self) -> Element<'_, Message> {
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let selected = index == self.active;
            let body = button::custom(
                Kind::Tab,
                container(
                    ui::styled(tab.name.as_str(), Type::LabelLarge)
                        .wrapping(iced::widget::text::Wrapping::None),
                )
                .padding([0.0, TAB_SIDE - 4.0]),
            )
            .shape(Shape::Flat)
            .selected(selected)
            .height(STRIP)
            .on_press(Message::SelectSheet(index));
            // The indicator hangs from the grid's edge, on the side of the
            // sheet it names.
            let indicator = container(space().height(3))
                .width(Fill)
                .style(move |theme: &Theme| {
                    let mut look = container::Style::default();
                    if selected {
                        look.background = Some(ui::Scheme::of(theme).primary.into());
                        look.border = iced::border::rounded(iced::border::bottom(3));
                    }
                    look
                });
            iced::widget::stack![body, container(indicator).padding([0.0, TAB_SIDE])].into()
        });
        let (offset, width, full) = self.tabs_at;
        let scroll = iced::widget::scrollable(iced::widget::row(tabs).spacing(2).align_y(Center))
            .id(self.tabs_id.clone())
            .direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new()
                    .width(0)
                    .scroller_width(0),
            ))
            .on_scroll(|viewport| {
                Message::TabsMoved(
                    viewport.absolute_offset().x,
                    viewport.bounds().width,
                    viewport.content_bounds().width,
                )
            })
            .width(Fill);
        let fade = |shown: bool, angle: f32| {
            container(
                space()
                    .width(if shown { TAB_FADE } else { 0.0 })
                    .height(Fill),
            )
            .style(move |theme: &Theme| {
                let color = ui::Scheme::of(theme).surface_container_low;
                container::Style {
                    background: Some(
                        iced::gradient::Linear::new(iced::Degrees(angle))
                            .add_stop(0.0, color)
                            .add_stop(1.0, ui::faded(color, 0.0))
                            .into(),
                    ),
                    ..container::Style::default()
                }
            })
        };
        let fades = iced::widget::row![
            fade(offset > 1.0, 90.0),
            space().width(Fill),
            fade(offset + width < full - 1.0, 270.0),
        ];
        mouse_area(iced::widget::stack![scroll, fades].width(Fill))
            .on_scroll(Message::TabsWheel)
            .into()
    }

    /// What the file has that the window does not show, in words.
    fn missing(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(unshown) = &self.unshown {
            let (charts, pictures) = (unshown.charts, unshown.pictures);
            let (shapes, comments) = (unshown.shapes, unshown.comments);
            for (there, words) in [
                (
                    charts > 0,
                    crate::fl!("sheet-missing-charts", count = charts),
                ),
                (
                    pictures > 0,
                    crate::fl!("sheet-missing-pictures", count = pictures),
                ),
                (
                    shapes > 0,
                    crate::fl!("sheet-missing-shapes", count = shapes),
                ),
                (
                    comments > 0,
                    crate::fl!("sheet-missing-comments", count = comments),
                ),
                (
                    unshown.conditional_formats,
                    crate::fl!("sheet-missing-conditional"),
                ),
                (unshown.sparklines, crate::fl!("sheet-missing-sparklines")),
                (unshown.tables > 0, crate::fl!("sheet-missing-table-colors")),
            ] {
                if there {
                    parts.push(words);
                }
            }
        }
        if self.hidden > 0 {
            parts.push(crate::fl!("sheet-missing-sheets", count = self.hidden));
        }
        (!parts.is_empty()).then(|| crate::fl!("sheet-missing", list = parts.join(", ")))
    }

    fn status(&self) -> String {
        let viewer = &self.viewer;
        let mut parts = Vec::new();
        if let Some(share) = self.exporting {
            parts.push(crate::fl!(
                "sheet-exporting",
                percent = ((share * 100.0).floor() as i64)
            ));
        }
        // The names above the columns are not one of the rows.
        let rows = viewer.rows() - Row::from(viewer.named());
        if self.phase == Phase::Ready {
            let shown = text::grouped(rows);
            parts.push(match viewer.shape.rows {
                prev_sheet::Count::Exact(_) => {
                    crate::fl!("sheet-rows", count = rows, shown = shown)
                }
                prev_sheet::Count::Estimate(_) => {
                    crate::fl!("sheet-rows-estimate", shown = shown)
                }
            });
        }
        let area = viewer.area();
        if area.cells() > 1 {
            // The names that go with whole columns are not a row of them.
            let names = Row::from(viewer.named() && area.top == 0 && area.bottom > 0);
            let tall = area.bottom - area.top + 1 - names;
            let wide = u64::from(area.right - area.left) + 1;
            parts.push(crate::fl!(
                "sheet-selection-size",
                rows_text = text::grouped(tall),
                columns_text = text::grouped(wide)
            ));
            if let Some(sums) = self.sums.filter(|sums| sums.numbers > 0) {
                parts.push(crate::fl!(
                    "sheet-sum",
                    value = text::Separators::current().number(sums.sum)
                ));
                parts.push(crate::fl!(
                    "sheet-average",
                    value = text::Separators::current().number(sums.sum / sums.numbers as f64)
                ));
            }
        }
        parts.join("   ")
    }

    fn toolbar(&self) -> Element<'_, Message> {
        component::toolbar(iced::widget::responsive(move |size| {
            self.toolbar_at(size.width)
        }))
    }

    fn toolbar_at(&self, width: f32) -> Element<'_, Message> {
        let _fixed = ui::dir::fixed();
        use ui::toolbar::{Priority, Toolbar};
        let total = self.hits.list.len();
        let matches = if self.query.trim().is_empty() {
            String::new()
        } else if total == 0 && self.searching {
            crate::fl!("sheet-searching")
        } else if total == 0 {
            crate::fl!("sheet-not-found")
        } else {
            let current = self.hits.current.map_or(0, |current| current + 1);
            if self.searching {
                crate::fl!(
                    "sheet-match-more",
                    current = text::grouped(current as u64),
                    total = text::grouped(total as u64)
                )
            } else {
                crate::fl!(
                    "sheet-match",
                    current = text::grouped(current as u64),
                    total = text::grouped(total as u64)
                )
            }
        };
        let ready = self.phase == Phase::Ready;
        let mut bar = Toolbar::new(
            width,
            self.fullscreen,
            Message::ToggleFullscreen,
            Message::CloseWindow,
        );
        bar.group([ui::open_file(Message::Open)], Priority::Open);

        let reference = self.viewer.reference();
        let goto = text_input("", self.goto_input.as_deref().unwrap_or(&reference))
            .id(self.goto_field.clone())
            .on_input(Message::GoToChanged)
            .on_submit(Message::GoToSubmitted)
            .style(style::bare_field)
            .align_x(Center)
            .size(14)
            .padding([5, 4])
            .width(84);
        bar.push(
            {
                let _reading = ui::dir::reading();
                // The search field's quiet pill, smaller: a place to type.
                let field = container(goto)
                    .padding([0, 8])
                    .height(30)
                    .align_y(Center)
                    .style(|theme: &Theme| {
                        let scheme = ui::Scheme::of(theme);
                        container::Style {
                            background: Some(
                                ui::faded(scheme.surface_container_lowest, 0.22).into(),
                            ),
                            border: iced::Border {
                                radius: 15.0.into(),
                                width: 1.0,
                                color: ui::faded(scheme.outline, 0.24),
                            },
                            ..container::Style::default()
                        }
                    });
                component::glass_tool(component::tip(
                    container(field)
                        .padding([0, 6])
                        .height(component::TOOL_WIDTH)
                        .align_y(Center),
                    crate::fl!("sheet-go-to"),
                ))
            },
            84.0 + 28.0,
            Priority::Page,
        );
        bar.zoom(
            (
                crate::fl!("sheet-smaller"),
                (self.viewer.zoom > 0).then_some(Message::ZoomOut),
            ),
            crate::fl!("sheet-zoom", percent = self.zoom_percent()),
            (crate::fl!("sheet-actual-size"), Message::ActualSize),
            (
                crate::fl!("sheet-larger"),
                (self.viewer.zoom + 1 < ZOOMS.len()).then_some(Message::ZoomIn),
            ),
        );
        bar.actions();
        bar.search(
            text_input(&crate::fl!("sheet-search"), &self.query)
                .align_x(ui::dir::input_align(&self.query))
                .id(self.search_field.clone())
                .on_input(Message::SearchChanged)
                .on_submit(Message::NextMatch),
            matches,
            (total > 0).then_some((Message::PreviousMatch, Message::NextMatch)),
            &self.search_in_more,
        );
        if self.delimited {
            bar.edit(
                crate::fl!("sheet-open-as-text"),
                false,
                (ready && self.size_on_disk <= LARGEST_TEXT).then_some(Message::OpenAsText),
            );
        }
        let export: Element<'_, Message> = if ready && self.exporting.is_none() {
            dropdown::icon_menu(
                Icon::FileExport,
                vec![
                    Entry::item(crate::fl!("sheet-export-csv"), Message::Export)
                        .icon(Icon::FileExport),
                ],
            )
            .size(button::Size::Small)
            .tip(crate::fl!("export-title"))
            .open(self.export_menu, Message::ExportMenu)
            .into()
        } else {
            component::tip(
                ui::icon_button(Icon::FileExport).kind(Kind::Tonal),
                crate::fl!("export-title"),
            )
        };
        bar.tool(export, Priority::Export);
        bar.options(
            Message::ToggleFloatingBars,
            (crate::fl!("sheet-settings"), Message::OpenSettings),
        );
        bar.finish(
            self.overflow_open,
            Message::Overflow(!self.overflow_open),
            Message::Overflow(false),
        )
    }
}

/// The words beside the scrollbar's thumb while it is dragged.
fn label_for(row: Row) -> String {
    crate::fl!("sheet-row-bubble", row = text::grouped(row + 1))
}
