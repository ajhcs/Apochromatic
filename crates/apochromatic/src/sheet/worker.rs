//! The threads that do a window's sheet work, so the interface thread never
//! touches the file and never waits.
//!
//! One thread reads: it opens the file, then answers read requests, and only
//! the newest request is answered. The map of the sheet is made on a thread
//! of its own, and so is each search, copy and edge scan, which can take
//! long. Everything comes back as [`Event`]s.

use std::collections::{HashSet, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use apochromatic_sheet::{
    Block, Cancel, Column, Detail, Error, Hit, Layout, Query, Row, Shape, Sheet, Style, StyleId,
    Unshown, UsualText,
};
use iced::futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

use super::cache::{self, Key};
use super::export;
use super::model::Resolved;
use super::open::{self, Tab, Workbook};
use crate::filetype::Sheets;

/// The most cells one copy takes, and the most text it makes.
pub const COPY_CELLS: u64 = 1_000_000;
const COPY_BYTES: usize = 64 << 20;
/// How far Ctrl+arrow looks for the edge of the data.
const EDGE_ROWS: u64 = 1 << 20;
const EDGE_COLUMNS: u32 = 16_384;
/// Searching stops with this many matches.
pub const MOST_HITS: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug)]
pub struct ReadRequest {
    pub epoch: u64,
    pub keys: Vec<Key>,
    /// Memory to read into, from blocks the window let go.
    pub spare: Vec<Block>,
    pub cancel: Cancel,
}

#[derive(Debug)]
pub enum Command {
    /// Opens the file and its first sheet.
    Open {
        epoch: u64,
        path: PathBuf,
        kind: Sheets,
    },
    Use {
        epoch: u64,
        index: usize,
    },
    Read(ReadRequest),
    Find {
        epoch: u64,
        id: u64,
        query: Query,
        cancel: Cancel,
    },
    Copy {
        epoch: u64,
        id: u64,
        rows: Range<Row>,
        columns: Range<Column>,
        /// Whole columns, which take the names a dataset has for them along.
        named: bool,
        cancel: Cancel,
    },
    /// Reads one cell in full.
    Detail {
        epoch: u64,
        place: (Row, Column),
        cancel: Cancel,
    },
    /// Writes the sheet to a file as CSV.
    Export {
        epoch: u64,
        source: PathBuf,
        target: PathBuf,
        cancel: Cancel,
    },
    Edge {
        epoch: u64,
        id: u64,
        from: (Row, Column),
        direction: Direction,
        last: (Row, Column),
        cancel: Cancel,
    },
}

#[derive(Debug, Clone)]
pub enum CopyFailure {
    TooMuch,
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum Event {
    Workbook {
        tabs: Vec<Tab>,
        hidden: usize,
        first: usize,
    },
    /// A sheet is open; its map is being made.
    Ready {
        epoch: u64,
        shape: Shape,
        layout: Arc<Layout>,
        /// The look of cells without one of their own.
        usual: Arc<Resolved>,
    },
    Shape {
        epoch: u64,
        shape: Shape,
        layout: Option<Arc<Layout>>,
    },
    /// The whole sheet was read; what is on it that the grid leaves out.
    Mapped {
        epoch: u64,
        unshown: Option<Unshown>,
        /// The file breaks off: the rows counted are all that can be read.
        cut: bool,
    },
    Detail {
        epoch: u64,
        place: (Row, Column),
        detail: Result<Detail, String>,
    },
    /// How much of an export is written, from 0 to 1.
    Exporting(f32),
    Exported {
        target: PathBuf,
        result: Result<(), export::Failure>,
    },
    Block {
        epoch: u64,
        key: Key,
        block: Arc<Block>,
        styles: Vec<(StyleId, Arc<Resolved>)>,
    },
    Hits {
        epoch: u64,
        id: u64,
        hits: Vec<Hit>,
    },
    Searched {
        epoch: u64,
        id: u64,
    },
    Copied {
        epoch: u64,
        id: u64,
        result: Result<String, CopyFailure>,
    },
    Edge {
        epoch: u64,
        id: u64,
        target: (Row, Column),
    },
    /// Something could not be read. `changed` says the file was altered
    /// by another program.
    Failed {
        epoch: u64,
        changed: bool,
        error: String,
    },
}

/// The handle the window keeps. Dropping it stops the threads.
pub struct Worker {
    commands: Sender<Command>,
}

impl Worker {
    pub fn start() -> (Self, UnboundedReceiver<Event>) {
        let (commands, receiver) = channel();
        let (events, stream) = unbounded();
        let spawned = std::thread::Builder::new()
            .name("Apochromatic-sheet-reader".into())
            .spawn(move || run(&receiver, &events));
        if let Err(error) = spawned {
            log_failure(&error);
        }
        (Self { commands }, stream)
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

fn log_failure(error: &std::io::Error) {
    eprintln!("Apochromatic: could not start a sheet thread: {error}");
}

#[derive(Default)]
struct State {
    workbook: Option<Arc<Workbook>>,
    sheet: Option<Arc<dyn Sheet>>,
    epoch: u64,
    /// Styles already sent for this sheet.
    sent: HashSet<StyleId>,
    /// The text of cells without a look, where the file has one.
    usual: Option<UsualText>,
    map: Option<Cancel>,
    /// The column count last told to the window.
    columns: u32,
}

fn run(commands: &Receiver<Command>, events: &UnboundedSender<Event>) {
    let mut state = State::default();
    let mut queued: VecDeque<Command> = VecDeque::new();
    loop {
        let command = match queued.pop_front() {
            Some(command) => command,
            None => match commands.recv() {
                Ok(command) => command,
                Err(_) => break,
            },
        };
        match command {
            Command::Read(request) => state.read(request, commands, &mut queued, events),
            other => state.handle(other, events),
        }
    }
    if let Some(map) = &state.map {
        map.cancel();
    }
}

impl State {
    fn handle(&mut self, command: Command, events: &UnboundedSender<Event>) {
        match command {
            Command::Open { epoch, path, kind } => match open::open(&path, kind) {
                Ok(workbook) => {
                    let first = workbook.first;
                    let _ = events.unbounded_send(Event::Workbook {
                        tabs: workbook.tabs.clone(),
                        hidden: workbook.hidden,
                        first,
                    });
                    let cells = workbook.tabs.get(first).is_some_and(|tab| tab.cells);
                    self.workbook = Some(Arc::new(workbook));
                    if cells {
                        self.use_sheet(epoch, first, events);
                    }
                }
                Err(error) => fail(events, epoch, &error),
            },
            Command::Use { epoch, index } => self.use_sheet(epoch, index, events),
            Command::Read(_) => {}
            Command::Find {
                epoch,
                id,
                query,
                cancel,
            } => {
                if let Some(sheet) = self.current(epoch) {
                    spawn_find(sheet, epoch, id, query, cancel, events.clone());
                }
            }
            Command::Copy {
                epoch,
                id,
                rows,
                columns,
                named,
                cancel,
            } => {
                if let Some(sheet) = self.current(epoch) {
                    spawn("copy", events, move |events| {
                        let result = copy(&*sheet, rows, columns, named, &cancel);
                        if let Some(result) = result {
                            let _ = events.unbounded_send(Event::Copied { epoch, id, result });
                        }
                    });
                }
            }
            Command::Detail {
                epoch,
                place,
                cancel,
            } => {
                if let Some(sheet) = self.current(epoch) {
                    spawn("cell", events, move |events| {
                        let detail = match sheet.detail(place.0, place.1, &cancel) {
                            Ok(detail) => Ok(detail),
                            Err(Error::Cancelled) => return,
                            Err(error) => Err(error.to_string()),
                        };
                        let _ = events.unbounded_send(Event::Detail {
                            epoch,
                            place,
                            detail,
                        });
                    });
                }
            }
            Command::Export {
                epoch,
                source,
                target,
                cancel,
            } => {
                if let Some(sheet) = self.current(epoch) {
                    spawn("export", events, move |events| {
                        let result =
                            export::to_csv(&*sheet, &source, &target, &cancel, &mut |share| {
                                let _ = events.unbounded_send(Event::Exporting(share));
                            });
                        let _ = events.unbounded_send(Event::Exported { target, result });
                    });
                }
            }
            Command::Edge {
                epoch,
                id,
                from,
                direction,
                last,
                cancel,
            } => {
                if let Some(sheet) = self.current(epoch) {
                    spawn("edge", events, move |events| {
                        if let Some(target) = edge(&*sheet, from, direction, last, &cancel) {
                            let _ = events.unbounded_send(Event::Edge { epoch, id, target });
                        }
                    });
                }
            }
        }
    }

    fn current(&self, epoch: u64) -> Option<Arc<dyn Sheet>> {
        (epoch == self.epoch).then(|| self.sheet.clone()).flatten()
    }

    fn use_sheet(&mut self, epoch: u64, index: usize, events: &UnboundedSender<Event>) {
        if let Some(map) = self.map.take() {
            map.cancel();
        }
        self.epoch = epoch;
        self.sheet = None;
        self.sent.clear();
        self.columns = 0;
        let Some(workbook) = self.workbook.clone() else {
            return;
        };
        let sheet = match workbook.sheet(index) {
            Ok(sheet) => sheet,
            Err(error) => return fail(events, epoch, &error),
        };
        let layout = sheet.layout();
        self.usual.clone_from(&layout.text);
        let usual = Resolved::new(Style::default(), layout.text.as_ref());
        let _ = events.unbounded_send(Event::Ready {
            epoch,
            shape: sheet.shape(),
            layout: Arc::clone(&layout),
            usual: Arc::new(usual),
        });
        self.sheet = Some(Arc::clone(&sheet));
        let cancel = Cancel::default();
        self.map = Some(cancel.clone());
        spawn("map", events, move |events| {
            let mut last = layout;
            let result = sheet.map(&cancel, &mut |shape| {
                let current = sheet.layout();
                let changed = !Arc::ptr_eq(&current, &last);
                if changed {
                    last = Arc::clone(&current);
                }
                let sent = events.unbounded_send(Event::Shape {
                    epoch,
                    shape: shape.clone(),
                    layout: changed.then_some(current),
                });
                if sent.is_err() {
                    cancel.cancel();
                }
            });
            // The rows before the damage are still worth reading.
            let cut = matches!(result, Err(Error::Damaged(_))) && sheet.shape().rows.rows() > 0;
            match result {
                Err(Error::Cancelled) => {}
                Err(error) if !cut => fail(&events, epoch, &error),
                _ => {
                    let layout = sheet.layout();
                    let _ = events.unbounded_send(Event::Shape {
                        epoch,
                        shape: sheet.shape(),
                        layout: Some(layout),
                    });
                    let _ = events.unbounded_send(Event::Mapped {
                        epoch,
                        unshown: workbook.unshown(index),
                        cut,
                    });
                }
            }
        });
    }

    /// Reads the blocks asked for, in order, until a newer request arrives.
    fn read(
        &mut self,
        first: ReadRequest,
        commands: &Receiver<Command>,
        queued: &mut VecDeque<Command>,
        events: &UnboundedSender<Event>,
    ) {
        let mut request = Some(first);
        while let Some(current) = request.take() {
            let mut spare = current.spare;
            let Some(sheet) = self.current(current.epoch) else {
                continue;
            };
            for key in current.keys {
                if let Some(newer) = take_newer(commands, queued) {
                    request = Some(newer);
                    break;
                }
                if current.cancel.is_cancelled() {
                    break;
                }
                let mut block = spare.pop().unwrap_or_default();
                let total = sheet.shape().columns;
                let result =
                    sheet.read(key.rows(), key.columns(total), &current.cancel, &mut block);
                match result {
                    Ok(()) => {
                        let styles = self.new_styles(&*sheet, &block);
                        // A read can find columns the first rows did not show.
                        let shape = sheet.shape();
                        if shape.columns != self.columns {
                            self.columns = shape.columns;
                            let layout = sheet.layout();
                            let _ = events.unbounded_send(Event::Shape {
                                epoch: current.epoch,
                                shape,
                                layout: Some(layout),
                            });
                        }
                        let sent = events.unbounded_send(Event::Block {
                            epoch: current.epoch,
                            key,
                            block: Arc::new(block),
                            styles,
                        });
                        if sent.is_err() {
                            return;
                        }
                    }
                    Err(Error::Cancelled) => break,
                    Err(error) => {
                        fail(events, current.epoch, &error);
                        break;
                    }
                }
            }
        }
    }

    /// The styles a block names that the window has not been given, with
    /// their faces loaded, so that the window can draw them at once.
    fn new_styles(&mut self, sheet: &dyn Sheet, block: &Block) -> Vec<(StyleId, Arc<Resolved>)> {
        let mut styles = Vec::new();
        for cell in block.cells() {
            if cell.style != StyleId::default() && self.sent.insert(cell.style) {
                let look = Resolved::new(sheet.style(cell.style), self.usual.as_ref());
                styles.push((cell.style, Arc::new(look)));
            }
        }
        styles
    }
}

/// The newest read request waiting, if there is one. Other commands are put
/// aside for after the read.
fn take_newer(commands: &Receiver<Command>, queued: &mut VecDeque<Command>) -> Option<ReadRequest> {
    let mut newest = None;
    loop {
        match commands.try_recv() {
            Ok(Command::Read(request)) => newest = Some(request),
            Ok(other) => queued.push_back(other),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => return newest,
        }
    }
}

fn fail(events: &UnboundedSender<Event>, epoch: u64, error: &Error) {
    let _ = events.unbounded_send(Event::Failed {
        epoch,
        changed: matches!(error, Error::Changed),
        error: error.to_string(),
    });
}

fn spawn(
    name: &str,
    events: &UnboundedSender<Event>,
    work: impl FnOnce(UnboundedSender<Event>) + Send + 'static,
) {
    let events = events.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("Apochromatic-sheet-{name}"))
        .spawn(move || work(events));
    if let Err(error) = spawned {
        log_failure(&error);
    }
}

fn spawn_find(
    sheet: Arc<dyn Sheet>,
    epoch: u64,
    id: u64,
    query: Query,
    cancel: Cancel,
    events: UnboundedSender<Event>,
) {
    spawn("find", &events, move |events| {
        let mut total = 0usize;
        let result = sheet.find(&query, &cancel, &mut |hits| {
            let room = MOST_HITS.saturating_sub(total);
            total += hits.len().min(room);
            if room > 0 {
                let kept = hits[..hits.len().min(room)].to_vec();
                let _ = events.unbounded_send(Event::Hits {
                    epoch,
                    id,
                    hits: kept,
                });
            }
            if total >= MOST_HITS {
                cancel.cancel();
            }
        });
        // A search stopped by a newer one says nothing more.
        let finished = match &result {
            Ok(()) => true,
            Err(Error::Cancelled) => total >= MOST_HITS,
            Err(_) => false,
        };
        if let Err(error) = &result
            && !matches!(error, Error::Cancelled)
        {
            fail(&events, epoch, error);
        }
        if finished {
            let _ = events.unbounded_send(Event::Searched { epoch, id });
        }
    });
}
/// The cells of a range as tab-separated text, Excel's way: a cell with a
/// tab, a quote or a line break is quoted. One cell alone is its text and
/// nothing else, to paste into a sentence. `None` when cancelled.
fn copy(
    sheet: &dyn Sheet,
    rows: Range<Row>,
    columns: Range<Column>,
    named: bool,
    cancel: &Cancel,
) -> Option<Result<String, CopyFailure>> {
    let wide = u64::from(columns.end.saturating_sub(columns.start));
    let tall = rows.end.saturating_sub(rows.start);
    if wide == 1 && tall == 1 {
        return match sheet.detail(rows.start, columns.start, cancel) {
            Ok(detail) => Some(Ok(detail.text)),
            Err(Error::Cancelled) => None,
            Err(error) => Some(Err(CopyFailure::Failed(error.to_string()))),
        };
    }
    if wide.saturating_mul(tall) > COPY_CELLS {
        return Some(Err(CopyFailure::TooMuch));
    }
    let mut text = String::new();
    let layout = sheet.layout();
    if named && !layout.fields.is_empty() {
        for column in columns.clone() {
            if column > columns.start {
                text.push('\t');
            }
            if let Some(field) = layout.fields.get(column as usize) {
                push_field(&mut text, &field.name);
            }
        }
        text.push('\n');
    }
    let mut block = Block::default();
    let mut row = rows.start;
    while row < rows.end {
        let end = (row + cache::ROW_BLOCK * 4).min(rows.end);
        match sheet.read_whole(row..end, columns.clone(), cancel, &mut block) {
            Ok(()) => {}
            Err(Error::Cancelled) => return None,
            Err(error) => return Some(Err(CopyFailure::Failed(error.to_string()))),
        }
        for line in row..end {
            let cells = block.row(line);
            let mut at = 0;
            for column in columns.clone() {
                if column > columns.start {
                    text.push('\t');
                }
                while at < cells.len() && cells[at].column < column {
                    at += 1;
                }
                if let Some(cell) = cells.get(at).filter(|cell| cell.column == column) {
                    push_field(&mut text, block.text(cell));
                }
            }
            text.push('\n');
        }
        if text.len() > COPY_BYTES {
            return Some(Err(CopyFailure::TooMuch));
        }
        row = end;
    }
    Some(Ok(text))
}

fn push_field(text: &mut String, field: &str) {
    if field.contains(['\t', '\n', '\r', '"']) {
        text.push('"');
        text.push_str(&field.replace('"', "\"\""));
        text.push('"');
    } else {
        text.push_str(field);
    }
}

/// Where Ctrl+arrow goes: along the data as Excel does, but looking no
/// further than a bound, so a sheet of millions of rows answers at once.
/// `None` when cancelled.
fn edge(
    sheet: &dyn Sheet,
    from: (Row, Column),
    direction: Direction,
    last: (Row, Column),
    cancel: &Cancel,
) -> Option<(Row, Column)> {
    let vertical = matches!(direction, Direction::Up | Direction::Down);
    let forward = matches!(direction, Direction::Down | Direction::Right);
    let (position, limit) = if vertical {
        (from.0, last.0)
    } else {
        (u64::from(from.1), u64::from(last.1))
    };
    let reach = if vertical {
        EDGE_ROWS
    } else {
        u64::from(EDGE_COLUMNS)
    };
    // The farthest place to look, in this direction.
    let bound = if forward {
        position.saturating_add(reach).min(limit)
    } else {
        position.saturating_sub(reach)
    };
    let mut line = Line::new(sheet, from, vertical, cancel);
    let mut filled = |at: u64| line.filled(at);
    let found = if forward {
        let here = filled(position)?;
        let next = if position < bound {
            filled(position + 1)?
        } else {
            false
        };
        if here && next {
            let mut at = position + 1;
            while at < bound && filled(at + 1)? {
                at += 1;
            }
            at
        } else {
            let mut at = position;
            loop {
                if at >= bound {
                    break bound;
                }
                at += 1;
                if filled(at)? {
                    break at;
                }
            }
        }
    } else {
        let here = filled(position)?;
        let next = if position > bound {
            filled(position - 1)?
        } else {
            false
        };
        if here && next {
            let mut at = position - 1;
            while at > bound && filled(at - 1)? {
                at -= 1;
            }
            at
        } else {
            let mut at = position;
            loop {
                if at <= bound {
                    break bound;
                }
                at -= 1;
                if filled(at)? {
                    break at;
                }
            }
        }
    };
    Some(if vertical {
        (found, from.1)
    } else {
        (from.0, Column::try_from(found).unwrap_or(from.1))
    })
}

/// A row or a column of the sheet, asked cell by cell and read in pieces.
struct Line<'a> {
    sheet: &'a dyn Sheet,
    fixed: u64,
    vertical: bool,
    cancel: &'a Cancel,
    block: Block,
    window: Range<u64>,
}

impl<'a> Line<'a> {
    const PIECE: u64 = 512;

    fn new(sheet: &'a dyn Sheet, from: (Row, Column), vertical: bool, cancel: &'a Cancel) -> Self {
        Self {
            sheet,
            fixed: if vertical { u64::from(from.1) } else { from.0 },
            vertical,
            cancel,
            block: Block::default(),
            window: 0..0,
        }
    }

    /// Whether the cell at `at` along the line holds text; `None` when the
    /// work is cancelled or the sheet cannot be read.
    fn filled(&mut self, at: u64) -> Option<bool> {
        if !self.window.contains(&at) {
            let start = at - at % Self::PIECE;
            let end = start + Self::PIECE;
            let result = if self.vertical {
                let column = Column::try_from(self.fixed).ok()?;
                self.sheet
                    .read(start..end, column..column + 1, self.cancel, &mut self.block)
            } else {
                let columns =
                    Column::try_from(start).ok()?..Column::try_from(end).unwrap_or(Column::MAX);
                self.sheet.read(
                    self.fixed..self.fixed + 1,
                    columns,
                    self.cancel,
                    &mut self.block,
                )
            };
            result.ok()?;
            self.window = start..end;
        }
        let cells = if self.vertical {
            self.block.row(at)
        } else {
            self.block.row(self.fixed)
        };
        Some(cells.iter().any(|cell| {
            let place = if self.vertical {
                0
            } else {
                u64::from(cell.column)
            };
            (self.vertical || place == at) && !self.block.text(cell).is_empty()
        }))
    }
}

#[cfg(test)]
mod tests {
    use apochromatic_sheet::Kind;

    use super::*;

    /// Column 0 filled on rows 2-4 and 8; row 3 filled on columns 1-2.
    struct Grid;

    impl Sheet for Grid {
        fn shape(&self) -> Shape {
            Shape {
                rows: apochromatic_sheet::Count::Exact(20),
                columns: 6,
                progress: 1.0,
            }
        }
        fn layout(&self) -> Arc<Layout> {
            Arc::new(Layout::default())
        }
        fn style(&self, _: StyleId) -> Style {
            Style::default()
        }
        fn map(&self, _: &Cancel, _: &mut dyn FnMut(&Shape)) -> apochromatic_sheet::Result<()> {
            Ok(())
        }
        fn read(
            &self,
            rows: Range<Row>,
            columns: Range<Column>,
            _: &Cancel,
            block: &mut Block,
        ) -> apochromatic_sheet::Result<()> {
            block.begin(rows.start);
            let end = rows.end.min(20);
            for row in rows.start..end {
                for column in columns.start..columns.end.min(6) {
                    let filled = (column == 0 && matches!(row, 2..=4 | 8))
                        || (row == 3 && matches!(column, 1 | 2));
                    if filled {
                        block.push(row, column, Kind::Text, StyleId(0), |out| out.push('x'));
                    }
                }
            }
            block.finish(end);
            Ok(())
        }
        fn find(
            &self,
            _: &Query,
            _: &Cancel,
            _: &mut dyn FnMut(&[Hit]),
        ) -> apochromatic_sheet::Result<()> {
            Ok(())
        }
    }

    fn go(from: (Row, Column), direction: Direction) -> (Row, Column) {
        edge(&Grid, from, direction, (19, 5), &Cancel::default()).unwrap()
    }

    #[test]
    fn ctrl_arrow_runs_to_the_end_of_the_data_or_the_next_data() {
        // Inside a run: to its last cell.
        assert_eq!(go((2, 0), Direction::Down), (4, 0));
        assert_eq!(go((4, 0), Direction::Up), (2, 0));
        // At the end of a run: to the next data, then to the sheet's end.
        assert_eq!(go((4, 0), Direction::Down), (8, 0));
        assert_eq!(go((8, 0), Direction::Down), (19, 0));
        assert_eq!(go((0, 0), Direction::Down), (2, 0));
        assert_eq!(go((0, 0), Direction::Up), (0, 0));
        // Along a row.
        assert_eq!(go((3, 1), Direction::Right), (3, 2));
        assert_eq!(go((3, 0), Direction::Right), (3, 2));
        assert_eq!(go((3, 2), Direction::Right), (3, 5));
        assert_eq!(go((3, 2), Direction::Left), (3, 0));
    }

    #[test]
    fn copies_are_tab_separated_and_quoted_where_needed() {
        let text = copy(&Grid, 2..4, 0..3, false, &Cancel::default())
            .unwrap()
            .unwrap();
        assert_eq!(text, "x\t\t\nx\tx\tx\n");
        let one = copy(&Grid, 2..3, 0..1, false, &Cancel::default());
        assert_eq!(one.unwrap().unwrap(), "x");
        let mut quoted = String::new();
        push_field(&mut quoted, "a\t\"b\"");
        assert_eq!(quoted, "\"a\t\"\"b\"\"\"");
    }

    #[test]
    fn a_copy_that_is_too_large_is_refused_before_reading() {
        let refused = copy(&Grid, 0..COPY_CELLS, 0..2, false, &Cancel::default());
        assert!(matches!(refused, Some(Err(CopyFailure::TooMuch))));
    }
}
