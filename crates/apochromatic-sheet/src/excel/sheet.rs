//! One worksheet: a position in the file for any row, found from the saved
//! states of the decompressor, and the reads, the map and the search built
//! on it.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::Shared;
use super::binary::{self, Dialect};
use super::cells::{Content, Ctx};
use super::formula::{self, Master};
use super::inflate::{Checkpoint, Progress, Pump, Stream};
use super::read_at::ReadAt;
use super::related::Related;
use super::scan::{self, AnyScanner, Body, Cells, Flow, Head, MAX_ROWS, RowHead, Scanner, Sink};
use super::xls;
use super::xlsb::{self, Late};
use super::xml::{attr, unescape_into};
use super::zip::PartSpan;
use crate::{
    Block, Cancel, Column, Count, Detail, Error, Hit, Layout, Merged, Query, Result, Row, Shape,
    Sheet, Style, StyleId, UsualText,
};

/// The width of a digit in the usual default font, in logical pixels, which
/// turns the file's column widths (counted in digits) into pixels.
const DIGIT_WIDTH: f32 = 7.0;
/// Rows of 15 points are the grid's usual height.
const DEFAULT_ROW_PIXELS: f32 = 20.0;
const MAX_MERGES: usize = 1_000_000;
/// A record before the rows is small.
const MAX_HEAD: usize = 16 << 20;
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// A state to start reading from: the decompressor as it was, and the first
/// row that begins after it.
struct Mark {
    checkpoint: Checkpoint,
    first_row: Row,
    /// Where that row starts in the output.
    offset: u64,
}

/// Parts of a sheet the engine does not show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unshown {
    pub charts: u32,
    pub pictures: u32,
    /// Shapes, text boxes and the like.
    pub shapes: u32,
    pub comments: u32,
    pub conditional_formats: bool,
    pub data_validations: bool,
    pub pivot_tables: u32,
    pub tables: u32,
    pub sparklines: bool,
    /// False while the sheet's end, where some of this is listed, is not yet
    /// read.
    pub complete: bool,
}

impl Unshown {
    pub fn is_empty(&self) -> bool {
        *self
            == Self {
                complete: self.complete,
                ..Self::default()
            }
    }
}

#[derive(Default)]
struct Tail {
    conditional_formats: bool,
    data_validations: bool,
    sparklines: bool,
    tables: u32,
}

pub(crate) struct ExcelSheet {
    shared: Arc<Shared>,
    /// Where the sheet is read from: the workbook, or a copy of an `.xls`
    /// sheet that had to be sorted.
    source: Arc<dyn ReadAt>,
    span: PartSpan,
    /// Where the rows begin in a binary sheet.
    rows_at: u64,
    head: Head,
    prefix: Vec<u8>,
    /// The part's path in the archive, to find its relationships.
    path: String,
    layout: Mutex<Arc<Layout>>,
    marks: Mutex<Vec<Arc<Mark>>>,
    tail: Mutex<Tail>,
    related: Mutex<Option<Related>>,
    rows_seen: AtomicU64,
    columns_seen: AtomicU32,
    progress: AtomicU32,
    complete: AtomicBool,
    /// The file ends in the middle of the rows.
    cut: AtomicBool,
    mapping: AtomicBool,
    /// The shared formulas met so far, by their number.
    masters: Mutex<HashMap<u32, Master>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// How far apart the saved states lie, in bytes of output.
///
/// A jump costs the time to decompress and skip half this distance on
/// average, and every state costs about 44 KB. At 1 MB a jump is a few
/// milliseconds and a 150 MB sheet keeps about 6 MB of states; the spacing
/// grows with the sheet so that the states of any sheet stay under about
/// 35 MB.
fn spacing(size: u64) -> u64 {
    (size / 768).clamp(1 << 20, 64 << 20)
}

impl ExcelSheet {
    pub(crate) fn open(shared: Arc<Shared>, span: PartSpan, path: String) -> Result<Self> {
        let mut source = Arc::clone(&shared.archive.source);
        let mut span = span;
        let (mut prefix, mut rows_at) = (Vec::new(), 0);
        let head = match shared.dialect {
            Dialect::Xml => {
                let (head, found) = read_head(&shared, &span)?;
                prefix = found;
                head
            }
            Dialect::Xlsb => {
                let (head, found) = read_binary_head(&shared, &span)?;
                rows_at = found;
                head
            }
            Dialect::Xls(_) => {
                let (head, sorted) = xls::read_head(&source, &span, shared.dialect)?;
                if let Some(sorted) = sorted {
                    (source, span) = xls::in_memory(sorted, source);
                }
                head
            }
        };
        let layout = build_layout(&head, head.merged.clone(), shared.styles().usual_text());
        Ok(Self {
            shared,
            source,
            span,
            rows_at,
            head,
            prefix,
            path,
            layout: Mutex::new(Arc::new(layout)),
            marks: Mutex::new(Vec::new()),
            tail: Mutex::new(Tail::default()),
            related: Mutex::new(None),
            rows_seen: AtomicU64::new(0),
            columns_seen: AtomicU32::new(0),
            progress: AtomicU32::new(0),
            complete: AtomicBool::new(false),
            cut: AtomicBool::new(false),
            mapping: AtomicBool::new(false),
            masters: Mutex::new(HashMap::new()),
        })
    }

    /// How many saved decompressor states the map has made.
    #[cfg(test)]
    pub(crate) fn saved_states(&self) -> usize {
        lock(&self.marks).len()
    }

    fn note_extent(&self, rows: Row, columns: Column) {
        self.rows_seen.fetch_max(rows, Ordering::Relaxed);
        self.columns_seen.fetch_max(columns, Ordering::Relaxed);
    }

    /// The stream, scanner and offset to read from for `row`.
    fn start_at(&self, row: Row) -> (Pump, AnyScanner) {
        let mark = {
            let marks = lock(&self.marks);
            let at = marks.partition_point(|mark| mark.first_row <= row);
            at.checked_sub(1).map(|at| Arc::clone(&marks[at]))
        };
        self.start_from(mark.as_deref())
    }

    fn start_from(&self, mark: Option<&Mark>) -> (Pump, AnyScanner) {
        let source = Arc::clone(&self.source);
        let (stream, at) = match mark {
            Some(mark) => (
                Stream::resume(source, self.span.clone(), &mark.checkpoint),
                mark.offset,
            ),
            None => (Stream::start(source, self.span.clone()), self.rows_at),
        };
        let first = mark.map(|mark| mark.first_row);
        let scanner = match (self.shared.dialect, first) {
            (Dialect::Xml, None) => AnyScanner::Xml(Scanner::new()),
            (Dialect::Xml, Some(first)) => AnyScanner::Xml(Scanner::resume(&self.prefix, first)),
            (dialect, first) => {
                AnyScanner::Binary(binary::Scanner::new(dialect, first.unwrap_or(0)))
            }
        };
        (Pump::new(stream, at), scanner)
    }

    /// What is in the file and not shown.
    pub(crate) fn unshown(&self) -> Unshown {
        if let Dialect::Xls(_) = self.shared.dialect {
            return self.head.unshown.clone();
        }
        let related = {
            let mut guard = lock(&self.related);
            guard
                .get_or_insert_with(|| super::related::count(&self.shared.archive, &self.path))
                .clone()
        };
        let tail = lock(&self.tail);
        Unshown {
            charts: related.charts,
            pictures: related.pictures,
            shapes: related.shapes,
            comments: related.comments,
            conditional_formats: tail.conditional_formats,
            data_validations: tail.data_validations,
            pivot_tables: related.pivot_tables,
            tables: related.tables.max(tail.tables),
            sparklines: tail.sparklines,
            complete: self.complete.load(Ordering::Acquire),
        }
    }

    fn estimate(&self) -> Row {
        let seen = self.rows_seen.load(Ordering::Relaxed);
        let progress = f32::from_bits(self.progress.load(Ordering::Relaxed));
        let claimed = self.head.dimension.map_or(0, |(rows, _)| rows);
        let scaled = if progress > 0.02 {
            (seen as f64 / f64::from(progress)) as Row
        } else {
            0
        };
        let guess = if claimed > 0 { claimed } else { scaled };
        guess.max(seen).min(MAX_ROWS)
    }

    fn threads() -> usize {
        match std::thread::available_parallelism().map_or(1, usize::from) {
            0..=2 => 1,
            cores => (cores / 2).min(8),
        }
    }
}

/// The tab color a sheet names, from the first bytes of its part.
pub(crate) fn tab_color(
    shared: &Arc<Shared>,
    span: &PartSpan,
) -> Result<Option<super::styles::Color>> {
    let head = match shared.dialect {
        Dialect::Xml => read_head(shared, span)?.0,
        Dialect::Xlsb => read_binary_head(shared, span)?.0,
        Dialect::Xls(_) => return Ok(None),
    };
    Ok(head.tab_color)
}

fn read_head(shared: &Arc<Shared>, span: &PartSpan) -> Result<(Head, Vec<u8>)> {
    struct HeadSink(Option<Head>);
    impl Sink for HeadSink {
        fn head(&mut self, head: &Head) -> Flow {
            self.0 = Some(head.clone());
            Flow::Stop
        }
        fn row(&mut self, _: &RowHead<'_>) -> Flow {
            Flow::Stop
        }
    }
    let mut pump = Pump::new(
        Stream::start(Arc::clone(&shared.archive.source), span.clone()),
        0,
    );
    let mut scanner = Scanner::new();
    let mut sink = HeadSink(None);
    while pump.step(|buf, base, last| scanner.feed(buf, base, last, &mut sink))? == Progress::More {
    }
    Ok((sink.0.unwrap_or_default(), scanner.prefix().to_vec()))
}

/// What an `.xlsb` sheet says before its rows, and where those begin.
fn read_binary_head(shared: &Arc<Shared>, span: &PartSpan) -> Result<(Head, u64)> {
    let source = Arc::clone(&shared.archive.source);
    let mut pump = Pump::new(Stream::start(source, span.clone()), 0);
    let mut head = Head {
        grid_lines: true,
        ..Head::default()
    };
    let mut rows_at = span.size;
    let mut read = |buf: &[u8], base: u64, _| {
        let mut at = 0;
        while let Some(record) = binary::record(buf, at, Dialect::Xlsb) {
            at = record.end;
            if xlsb::head_record(&record, &mut head) {
                rows_at = base + at as u64;
                return Ok((at, true));
            }
        }
        if buf.len() - at > MAX_HEAD {
            return Err(Error::Damaged(
                "a sheet begins with a record too large".into(),
            ));
        }
        Ok((at, false))
    };
    while pump.step(&mut read)? == Progress::More {}
    Ok((head, rows_at))
}

fn default_row_pixels(head: &Head) -> f32 {
    head.default_row_height
        .map_or(DEFAULT_ROW_PIXELS, |points| points * 4.0 / 3.0)
}

fn build_layout(head: &Head, merged: Vec<Merged>, text: UsualText) -> Layout {
    let mut widths: Vec<(Range<Column>, f32)> = head
        .columns
        .iter()
        .map(|spec| {
            let width = if spec.hidden {
                0.0
            } else {
                (spec.width * DIGIT_WIDTH).max(0.0)
            };
            (spec.first..spec.last.saturating_add(1), width)
        })
        .collect();
    widths.sort_by_key(|(range, _)| range.start);
    Layout {
        widths,
        digit_width: Some(DIGIT_WIDTH),
        text: Some(text),
        column_width: head.default_column_width.map(|digits| digits * DIGIT_WIDTH),
        row_height: Some(default_row_pixels(head)),
        frozen: head.frozen,
        header: false,
        right_to_left: head.right_to_left,
        grid_lines: head.grid_lines,
        merged,
        fields: Arc::default(),
    }
}

impl Sheet for ExcelSheet {
    fn shape(&self) -> Shape {
        let columns_seen = self.columns_seen.load(Ordering::Relaxed);
        if self.complete.load(Ordering::Acquire) {
            return Shape {
                rows: Count::Exact(self.rows_seen.load(Ordering::Relaxed)),
                columns: columns_seen,
                progress: 1.0,
            };
        }
        let claimed = self.head.dimension.map_or(0, |(_, columns)| columns);
        Shape {
            rows: Count::Estimate(self.estimate()),
            columns: columns_seen.max(claimed),
            progress: f32::from_bits(self.progress.load(Ordering::Relaxed)),
        }
    }

    fn layout(&self) -> Arc<Layout> {
        Arc::clone(&lock(&self.layout))
    }

    fn style(&self, id: StyleId) -> Style {
        self.shared.styles().style(id)
    }

    fn map(&self, cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()> {
        self.source.check()?;
        if self.complete.load(Ordering::Acquire) {
            return self.whole();
        }
        if self.mapping.swap(true, Ordering::AcqRel) {
            return Err(Error::Unsupported(
                "the sheet is already being mapped".into(),
            ));
        }
        let result = self.run_map(cancel, progress);
        self.mapping.store(false, Ordering::Release);
        result
    }

    fn read(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        self.source.check()?;
        block.begin(rows.start);
        let rows = rows.start..rows.end.min(MAX_ROWS);
        if rows.is_empty() {
            block.finish(rows.start);
            return Ok(());
        }
        let ctx = self.shared.ctx();
        let (mut pump, mut scanner) = self.start_at(rows.start);
        let mut sink = ReadSink {
            rows: rows.clone(),
            columns,
            block,
            ctx: &ctx,
            cancel,
            default_pixels: default_row_pixels(&self.head),
            last_seen: None,
            error: None,
        };
        loop {
            cancel.check()?;
            let progress = pump.step(|buf, base, last| scanner.feed(buf, base, last, &mut sink))?;
            if let Some(error) = sink.error.take() {
                return Err(error);
            }
            if progress != Progress::More {
                break;
            }
        }
        let seen = sink.last_seen;
        let end = match seen {
            Some(last) if scanner.is_done() || pump.stream.is_finished() => rows.end.min(last + 1),
            Some(_) => rows.end,
            None if scanner.is_done() || pump.stream.is_finished() => rows.start,
            None => rows.end,
        };
        if let Some(last) = seen {
            self.note_extent(last + 1, 0);
        }
        block.finish(end.max(rows.start));
        Ok(())
    }

    fn detail(&self, row: Row, column: Column, cancel: &Cancel) -> Result<Detail> {
        self.shared.archive.source.check()?;
        let ctx = self.shared.ctx();
        let (mut pump, mut scanner) = self.start_at(row);
        let mut sink = DetailSink {
            place: (row, column),
            ctx: &ctx,
            cancel,
            found: Detail::default(),
            shares: None,
            error: None,
        };
        while pump.step(|buf, base, last| scanner.feed(buf, base, last, &mut sink))?
            == Progress::More
        {
            cancel.check()?;
        }
        if let Some(error) = sink.error {
            return Err(error);
        }
        let mut detail = sink.found;
        if let Some(number) = sink.shares
            && let Some(master) = self.master(number, row, cancel)?
        {
            let down = row as i64 - master.row as i64;
            let across = i64::from(column) - i64::from(master.column);
            detail.formula = Some(format!("={}", formula::moved(&master.text, down, across)));
        }
        Ok(detail)
    }

    fn find(&self, query: &Query, cancel: &Cancel, found: &mut dyn FnMut(&[Hit])) -> Result<()> {
        self.source.check()?;
        if query.text.is_empty() {
            return Ok(());
        }
        let matcher = Matcher::new(query);
        let ctx = self.shared.ctx();
        let bits = ctx
            .strings
            .matching(cancel, |text| matcher.is_match(text))?;
        let marks: Vec<Arc<Mark>> = lock(&self.marks).clone();
        let finished = self.complete.load(Ordering::Acquire);
        let threads = Self::threads();
        if !finished || marks.is_empty() || threads < 2 {
            let mut hits = Vec::new();
            self.search_segment(
                None,
                u64::MAX,
                &ctx,
                &matcher,
                &bits,
                cancel,
                &mut hits,
                found,
            )?;
            if !hits.is_empty() {
                found(&hits);
            }
            return Ok(());
        }
        let segments = marks.len() + 1;
        let next = std::sync::atomic::AtomicUsize::new(0);
        let (sender, receiver) = mpsc::channel::<(usize, Result<Vec<Hit>>)>();
        let stop = Cancel::default();
        std::thread::scope(|scope| {
            for _ in 0..threads.min(segments) {
                let sender = sender.clone();
                let (marks, next, ctx, matcher, bits, stop) =
                    (&marks, &next, &ctx, &matcher, &bits, &stop);
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= segments || stop.is_cancelled() || cancel.is_cancelled() {
                            break;
                        }
                        let start = index.checked_sub(1).map(|at| &*marks[at]);
                        let end = marks.get(index).map_or(u64::MAX, |mark| mark.first_row);
                        let mut hits = Vec::new();
                        let result = self
                            .search_segment(
                                start,
                                end,
                                ctx,
                                matcher,
                                bits,
                                cancel,
                                &mut hits,
                                &mut |_| {},
                            )
                            .map(|()| hits);
                        if sender.send((index, result)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            let mut pending: Vec<Option<Vec<Hit>>> = (0..segments).map(|_| None).collect();
            let mut emit = 0usize;
            let mut outcome = Ok(());
            for (index, result) in receiver {
                match result {
                    Ok(hits) => pending[index] = Some(hits),
                    Err(error) => {
                        stop.cancel();
                        if outcome.is_ok() {
                            outcome = Err(error);
                        }
                        continue;
                    }
                }
                while let Some(hits) = pending.get_mut(emit).and_then(Option::take) {
                    if !hits.is_empty() {
                        found(&hits);
                    }
                    emit += 1;
                }
            }
            outcome.and_then(|()| cancel.check())
        })
    }
}

impl ExcelSheet {
    /// The formula that others share, which is written in the first of its
    /// cells. Those above `row` are read once for each number not met yet.
    fn master(&self, number: u32, row: Row, cancel: &Cancel) -> Result<Option<Master>> {
        if let Some(master) = lock(&self.masters).get(&number) {
            return Ok(Some(master.clone()));
        }
        let (mut pump, mut scanner) = self.start_from(None);
        let mut sink = MasterSink {
            last: row,
            masters: &self.masters,
        };
        while pump.step(|buf, base, last| scanner.feed(buf, base, last, &mut sink))?
            == Progress::More
        {
            cancel.check()?;
        }
        Ok(lock(&self.masters).get(&number).cloned())
    }

    /// Searches the rows from `start` to before row `end`.
    #[allow(clippy::too_many_arguments)]
    fn search_segment(
        &self,
        start: Option<&Mark>,
        end: Row,
        ctx: &Ctx,
        matcher: &Matcher,
        bits: &[u64],
        cancel: &Cancel,
        hits: &mut Vec<Hit>,
        found: &mut dyn FnMut(&[Hit]),
    ) -> Result<()> {
        let (mut pump, mut scanner) = self.start_from(start);
        let mut sink = FindSink {
            end,
            ctx,
            matcher,
            bits,
            cancel,
            hits,
            scratch: String::new(),
            error: None,
        };
        loop {
            cancel.check()?;
            let progress = pump.step(|buf, base, last| scanner.feed(buf, base, last, &mut sink))?;
            if let Some(error) = sink.error.take() {
                return Err(error);
            }
            if sink.hits.len() >= 4096 {
                found(sink.hits);
                sink.hits.clear();
            }
            if progress != Progress::More {
                return Ok(());
            }
        }
    }

    fn run_map(&self, cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()> {
        lock(&self.marks).clear();
        let (mut pump, mut scanner) = self.start_from(None);
        let mut sink = MapSink {
            sheet: self,
            pending: None,
            last_mark_row: None,
            rows: 0,
            columns: 0,
            merges: self.head.merged.clone(),
            tail: Tail::default(),
        };
        let gap = spacing(self.span.size);
        let mut next_state = gap;
        let size = self.span.size.max(1) as f64;
        let mut last_report = Instant::now();
        loop {
            cancel.check()?;
            if sink.pending.is_none() && pump.position() >= next_state && !pump.stream.is_finished()
            {
                sink.pending = Some(pump.stream.checkpoint());
                next_state = pump.position() + gap;
            }
            let step = pump.step(|buf, base, last| scanner.feed(buf, base, last, &mut sink))?;
            self.note_extent(sink.rows, sink.columns);
            let done = (pump.position() as f64 / size).clamp(0.0, 1.0) as f32;
            self.progress.store(done.to_bits(), Ordering::Relaxed);
            if last_report.elapsed() >= PROGRESS_EVERY {
                last_report = Instant::now();
                progress(&self.shape());
            }
            if step != Progress::More {
                break;
            }
        }
        let MapSink {
            rows,
            columns,
            merges,
            tail,
            ..
        } = sink;
        self.rows_seen.store(rows, Ordering::Relaxed);
        self.columns_seen.store(columns, Ordering::Relaxed);
        self.progress.store(1.0f32.to_bits(), Ordering::Relaxed);
        let text = self.shared.styles().usual_text();
        let layout = build_layout(&self.head, merges, text);
        *lock(&self.layout) = Arc::new(layout);
        *lock(&self.tail) = tail;
        self.cut.store(scanner.is_cut(), Ordering::Relaxed);
        self.complete.store(true, Ordering::Release);
        progress(&self.shape());
        self.whole()
    }

    /// Once mapped: whether the file has all of the sheet.
    fn whole(&self) -> Result<()> {
        if !self.cut.load(Ordering::Relaxed) {
            return Ok(());
        }
        let rows = self.rows_seen.load(Ordering::Relaxed);
        Err(Error::Damaged(format!(
            "the file is damaged after its first {rows} rows"
        )))
    }
}

struct MapSink<'a> {
    sheet: &'a ExcelSheet,
    pending: Option<Checkpoint>,
    last_mark_row: Option<Row>,
    rows: Row,
    columns: Column,
    merges: Vec<Merged>,
    tail: Tail,
}

impl Sink for MapSink<'_> {
    fn row(&mut self, row: &RowHead<'_>) -> Flow {
        if let Some(checkpoint) = self
            .pending
            .take_if(|checkpoint| row.offset >= checkpoint.out)
            && self.last_mark_row.is_none_or(|last| row.row > last)
        {
            self.last_mark_row = Some(row.row);
            lock(&self.sheet.marks).push(Arc::new(Mark {
                checkpoint,
                first_row: row.row,
                offset: row.offset,
            }));
        }
        self.rows = row.row + 1;
        if let Some(last) = row.body.last_column() {
            self.columns = self.columns.max(last + 1);
        }
        Flow::Continue
    }

    fn tail(&mut self, name: &[u8], attrs: &[u8]) {
        match name {
            b"mergeCell" if self.merges.len() < MAX_MERGES => {
                if let Some(range) = attr(attrs, b"ref").and_then(scan::parse_range)
                    && range.rows < u64::from(u32::MAX)
                    && (range.rows > 1 || range.columns > 1)
                {
                    self.merges.push(Merged {
                        row: range.row,
                        column: range.column,
                        rows: range.rows as u32,
                        columns: range.columns,
                    });
                }
            }
            b"conditionalFormatting" => self.tail.conditional_formats = true,
            b"dataValidation" | b"dataValidations" => self.tail.data_validations = true,
            b"sparklineGroup" => self.tail.sparklines = true,
            b"tablePart" => self.tail.tables += 1,
            _ => {}
        }
    }

    fn record(&mut self, kind: u16, data: &[u8]) {
        match xlsb::late(kind, data) {
            Some(Late::Merged(area)) if self.merges.len() < MAX_MERGES => self.merges.push(area),
            Some(Late::Conditional) => self.tail.conditional_formats = true,
            Some(Late::Validations) => self.tail.data_validations = true,
            _ => {}
        }
    }
}

struct ReadSink<'a> {
    rows: Range<Row>,
    columns: Range<Column>,
    block: &'a mut Block,
    ctx: &'a Ctx,
    cancel: &'a Cancel,
    default_pixels: f32,
    last_seen: Option<Row>,
    error: Option<Error>,
}

impl Sink for ReadSink<'_> {
    fn row(&mut self, row: &RowHead<'_>) -> Flow {
        if row.row >= self.rows.end {
            return Flow::Stop;
        }
        self.last_seen = Some(row.row);
        if row.row < self.rows.start {
            return Flow::Continue;
        }
        let pixels = if row.hidden {
            0.0
        } else {
            row.height
                .map_or(self.default_pixels, |points| points * 4.0 / 3.0)
        };
        if row.hidden || row.custom_height || (pixels - self.default_pixels).abs() > 0.5 {
            self.block.set_height(row.row, pixels);
        }
        let mut previous: Option<Column> = None;
        for raw in row.body.cells() {
            if raw.column >= self.columns.end {
                break;
            }
            if raw.column < self.columns.start || previous.is_some_and(|last| raw.column <= last) {
                continue;
            }
            previous = Some(raw.column);
            let content = raw.content;
            if content.is_empty() && raw.style == 0 {
                continue;
            }
            let (ctx, cancel, error) = (self.ctx, self.cancel, &mut self.error);
            self.block.push(
                row.row,
                raw.column,
                content.kind(),
                StyleId(raw.style),
                |out| {
                    if let Err(failure) = ctx.write(content, raw.style, cancel, out) {
                        *error = Some(failure);
                    }
                },
            );
            if self.error.is_some() {
                return Flow::Stop;
            }
        }
        Flow::Continue
    }
}

struct DetailSink<'a> {
    place: (Row, Column),
    ctx: &'a Ctx,
    cancel: &'a Cancel,
    found: Detail,
    /// The shared formula of the cell, to be looked up.
    shares: Option<u32>,
    error: Option<Error>,
}

impl Sink for DetailSink<'_> {
    fn row(&mut self, row: &RowHead<'_>) -> Flow {
        if row.row < self.place.0 {
            return Flow::Continue;
        }
        if row.row > self.place.0 {
            return Flow::Stop;
        }
        let cell = row.body.cells().find(|cell| cell.column == self.place.1);
        let Some(raw) = cell else {
            return Flow::Stop;
        };
        let content = raw.content;
        self.found.kind = content.kind();
        if let Err(error) = self
            .ctx
            .write(content, raw.style, self.cancel, &mut self.found.text)
        {
            self.error = Some(error);
        }
        let stored = match content {
            Content::Number(value) => Some(value.to_string()),
            Content::Iso(raw) => std::str::from_utf8(raw).ok().map(str::to_owned),
            _ => None,
        };
        self.found.raw = stored.filter(|stored| *stored != self.found.text);
        // The binary formats keep formulas in a form of their own, which is
        // not turned back into text.
        let formula = match row.body {
            Body::Xml(body, names) => Cells::new(body, names)
                .find(|cell| cell.column == self.place.1)
                .and_then(|cell| cell.formula),
            Body::Binary(..) => None,
        };
        if let Some(formula) = formula {
            if formula.text.is_empty() {
                self.shares = formula.shared();
            } else {
                let mut text = String::from("=");
                unescape_into(formula.text, &mut text);
                self.found.formula = Some(text);
            }
        }
        Flow::Stop
    }
}

struct MasterSink<'a> {
    last: Row,
    masters: &'a Mutex<HashMap<u32, Master>>,
}

impl Sink for MasterSink<'_> {
    fn row(&mut self, row: &RowHead<'_>) -> Flow {
        /// More shared formulas than a sheet has in practice.
        const MOST: usize = 100_000;
        if row.row > self.last {
            return Flow::Stop;
        }
        let Body::Xml(body, names) = row.body else {
            return Flow::Stop;
        };
        for raw in Cells::new(body, names) {
            let Some(formula) = raw.formula.filter(|formula| !formula.text.is_empty()) else {
                continue;
            };
            if let Some(number) = formula.shared() {
                let mut masters = lock(self.masters);
                if masters.len() >= MOST {
                    return Flow::Stop;
                }
                masters.entry(number).or_insert_with(|| {
                    let mut text = String::new();
                    unescape_into(formula.text, &mut text);
                    Master {
                        row: row.row,
                        column: raw.column,
                        text,
                    }
                });
            }
        }
        Flow::Continue
    }
}

struct FindSink<'a> {
    end: Row,
    ctx: &'a Ctx,
    matcher: &'a Matcher,
    bits: &'a [u64],
    cancel: &'a Cancel,
    hits: &'a mut Vec<Hit>,
    scratch: String,
    error: Option<Error>,
}

impl Sink for FindSink<'_> {
    fn row(&mut self, row: &RowHead<'_>) -> Flow {
        if row.row >= self.end {
            return Flow::Stop;
        }
        let mut previous: Option<Column> = None;
        for raw in row.body.cells() {
            if previous.is_some_and(|last| raw.column <= last) {
                continue;
            }
            previous = Some(raw.column);
            let content = raw.content;
            let matched = match self.test(content, raw.style) {
                Ok(matched) => matched,
                Err(error) => {
                    self.error = Some(error);
                    return Flow::Stop;
                }
            };
            if matched {
                self.hits.push(Hit {
                    row: row.row,
                    column: raw.column,
                });
            }
        }
        Flow::Continue
    }
}

impl FindSink<'_> {
    fn test(&mut self, content: Content<'_>, style: u32) -> Result<bool> {
        let format = self.ctx.styles.format(style);
        match content {
            Content::Empty => Ok(false),
            Content::Shared(id) if !format.has_text_section() => {
                let id = id as usize;
                Ok(self
                    .bits
                    .get(id / 64)
                    .is_some_and(|word| word >> (id % 64) & 1 == 1))
            }
            Content::Number(_) if format.is_general() && !self.matcher.number_like => Ok(false),
            Content::Bool(_)
            | Content::Error(_)
            | Content::Number(_)
            | Content::Text(_)
            | Content::Inline(_)
            | Content::Shared(_)
            | Content::Wide(_)
            | Content::Narrow(_)
            | Content::Encoded(..)
            | Content::Code(_)
            | Content::Iso(_) => {
                self.scratch.clear();
                self.ctx
                    .write(content, style, self.cancel, &mut self.scratch)?;
                Ok(self.matcher.is_match(&self.scratch))
            }
        }
    }
}

struct Matcher {
    needle: String,
    match_case: bool,
    ascii: bool,
    /// The query could be part of a number shown in General.
    number_like: bool,
}

impl Matcher {
    fn new(query: &Query) -> Self {
        let needle = if query.match_case {
            query.text.clone()
        } else {
            query.text.to_lowercase()
        };
        Self {
            ascii: needle.is_ascii(),
            number_like: needle
                .bytes()
                .all(|byte| byte.is_ascii_digit() || b".-+eE#NUM!".contains(&byte)),
            match_case: query.match_case,
            needle,
        }
    }

    fn is_match(&self, text: &str) -> bool {
        if self.match_case {
            return memchr::memmem::find(text.as_bytes(), self.needle.as_bytes()).is_some();
        }
        if !self.ascii {
            return text.to_lowercase().contains(&self.needle);
        }
        let needle = self.needle.as_bytes();
        let (first_lower, first_upper) = (needle[0], needle[0].to_ascii_uppercase());
        let hay = text.as_bytes();
        let mut from = 0usize;
        while let Some(at) = memchr::memchr2(first_lower, first_upper, &hay[from..]) {
            let start = from + at;
            if hay
                .get(start..start + needle.len())
                .is_some_and(|window| window.eq_ignore_ascii_case(needle))
            {
                return true;
            }
            from = start + 1;
        }
        false
    }
}
