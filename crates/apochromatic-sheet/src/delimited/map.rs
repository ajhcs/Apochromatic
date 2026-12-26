//! The map of rows: where every `every`th row starts, and how many rows
//! there are, found by reading the file in parts at the same time.
//!
//! A part does not know whether it begins inside a quoted field, so it is
//! scanned from each state it might begin in (two, rarely three). When the
//! parts are joined in order, the one that fits the state the part before
//! ended in is taken. The result is the same as that of a single scan from
//! the start, whatever the number of threads or the size of the parts; the
//! tests compare the two.
//!
//! The one thing a part cannot decide alone is the rule that a quote with no
//! partner within `cap` units is text. A quote opened in a part is judged
//! there. One carried from the part before is judged when the parts are
//! joined, and if it is found to be text the part it opened in is scanned again
//! from just after it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError, RwLock, mpsc};
use std::time::Duration;

use memchr::memchr;

use super::cursor::{Format, Scratch, project};
use super::machine::{CR, Gaps, LF, Lane, QUOTE, Rules, State, scan_lane, scan_plain};
use crate::source::Source;
use crate::{Cancel, Error, Result};

/// A row that is known to start at a place in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Mark {
    pub row: u64,
    pub offset: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Tuning {
    pub(crate) threads: usize,
    /// Units in a part.
    pub(crate) part: u64,
    /// See `machine`.
    pub(crate) cap: u64,
    /// Rows between marks, or units if that comes first.
    pub(crate) every: u64,
    pub(crate) span: u64,
    /// About how many bytes of the file a search job takes.
    pub(crate) job: u64,
}

impl Tuning {
    pub(crate) fn standard() -> Self {
        // For measuring: `APOCHROMATIC_SHEET_THREADS=1` reads with one thread.
        let threads = std::env::var("APOCHROMATIC_SHEET_THREADS")
            .ok()
            .and_then(|n| n.parse::<usize>().ok())
            .map_or(0, |n| n.max(1));
        Self {
            threads,
            part: 1 << 20,
            cap: 1 << 20,
            every: 1024,
            span: 256 << 10,
            job: 4 << 20,
        }
    }

    /// Decide once, using the sample already read for dialect detection.
    /// Zero asks for automatic settings. Explicit thread and test settings
    /// keep their part sizes and worker counts.
    pub(super) fn for_input(mut self, format: Format, sample: &[u8]) -> Self {
        if self.threads == 0 {
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            let bytes = format.data_end - format.data_start;
            self.threads = worker_count(cores, bytes, memchr(QUOTE, sample).is_some());
            // Keep the synchronous one-part path for small files. Bound
            // each worker's input buffer, including for two-byte units.
            if format.units() > self.part {
                self.part = (512 << 10) / format.unit;
            }
        }
        self
    }

    fn rules(&self, separator: u8) -> Rules {
        Rules {
            separator,
            cap: self.cap,
            gaps: Gaps {
                rows: self.every,
                units: self.span,
            },
        }
    }
}

/// Aim for at least two 512 KiB parts per worker. Quoted input can use
/// more cores, leaving capacity for the visible grid.
fn worker_count(cores: usize, bytes: u64, quoted: bool) -> usize {
    let work = (bytes >> 20).clamp(1, 12) as usize;
    let budget = if quoted {
        cores - cores.div_ceil(4)
    } else {
        (cores / 2).min(8)
    };
    budget.clamp(1, work)
}

#[test]
fn map_budget_respects_file_size_and_leaves_room_for_the_grid() {
    assert_eq!(worker_count(24, 200_000, true), 1);
    assert_eq!(worker_count(24, 2 << 20, false), 2);
    assert_eq!(worker_count(24, 8 << 20, true), 8);
    assert_eq!(worker_count(24, 1 << 30, false), 8);
    assert_eq!(worker_count(24, 1 << 30, true), 12);
    assert_eq!(worker_count(4, 1 << 30, true), 3);
    assert_eq!(worker_count(1, 1 << 30, true), 1);
}

/// What readers may look at while the map is made.
#[derive(Debug)]
pub(super) struct Map {
    marks: RwLock<Vec<Mark>>,
    /// Rows known to have ended.
    rows: AtomicU64,
    /// How far into the file the map reaches, in bytes.
    scanned: AtomicU64,
    /// The number of rows once known, else `u64::MAX`.
    total: AtomicU64,
}

impl Map {
    pub fn new(data_start: u64) -> Self {
        Self {
            marks: RwLock::new(vec![Mark {
                row: 0,
                offset: data_start,
            }]),
            rows: AtomicU64::new(0),
            scanned: AtomicU64::new(data_start),
            total: AtomicU64::new(u64::MAX),
        }
    }

    fn reset(&self, data_start: u64) {
        let mut marks = self.marks.write().unwrap_or_else(PoisonError::into_inner);
        marks.clear();
        marks.push(Mark {
            row: 0,
            offset: data_start,
        });
        self.rows.store(0, Ordering::Relaxed);
        self.scanned.store(data_start, Ordering::Relaxed);
        self.total.store(u64::MAX, Ordering::Relaxed);
    }

    /// The last mark at or before `row`.
    pub fn nearest(&self, row: u64) -> Mark {
        let marks = self.marks.read().unwrap_or_else(PoisonError::into_inner);
        let after = marks.partition_point(|mark| mark.row <= row);
        marks[after.saturating_sub(1)]
    }

    pub fn marks(&self) -> Vec<Mark> {
        self.marks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn rows_ended(&self) -> u64 {
        self.rows.load(Ordering::Relaxed)
    }

    pub fn scanned(&self) -> u64 {
        self.scanned.load(Ordering::Relaxed)
    }

    /// The number of rows, once the whole file has been read.
    pub fn total(&self) -> Option<u64> {
        Some(self.total.load(Ordering::Relaxed)).filter(|&total| total != u64::MAX)
    }
}

struct Part {
    end: u64,
    lanes: Vec<(State, Lane)>,
}

struct Context<'a> {
    source: &'a Source,
    f: Format,
    tuning: Tuning,
    parts: usize,
    map: &'a Map,
}

impl Context<'_> {
    fn part_end(&self, index: usize) -> u64 {
        ((index as u64 + 1).saturating_mul(self.tuning.part)).min(self.f.units())
    }
}

/// Reads units `from..to`, with one more before them and after them where
/// there is one, as the bytes to scan. Returns the unit before `from` (a line
/// feed at the start), the units, and how many to scan.
fn load<'s>(
    ctx: &Context<'_>,
    scratch: &'s mut Scratch,
    from: u64,
    to: u64,
) -> Result<(u8, &'s [u8], usize)> {
    let before = u64::from(from > 0);
    let after = u64::from(to < ctx.f.units());
    let low = from - before;
    let wanted = ((to + after - low) * ctx.f.unit) as usize;
    scratch.raw.resize(wanted, 0);
    if ctx.source.read_at(ctx.f.offset(low), &mut scratch.raw)? != wanted {
        return Err(Error::Changed);
    }
    let units: &[u8] = if ctx.f.unit == 1 {
        &scratch.raw
    } else {
        scratch.proj.clear();
        project(ctx.f.encoding, &scratch.raw, &mut scratch.proj);
        &scratch.proj
    };
    let (prev, data) = if before == 1 {
        (units[0], &units[1..])
    } else {
        (LF, units)
    };
    Ok((prev, data, (to - from) as usize))
}

/// The states a part may begin in, given the unit before it.
fn possible_states(index: usize, prev: u8, separator: u8) -> &'static [State] {
    if index == 0 {
        &[State::Start]
    } else if prev == separator || prev == LF || prev == CR {
        &[State::Start, State::Quoted]
    } else if prev == QUOTE {
        &[State::Start, State::Text, State::Quoted]
    } else {
        &[State::Text, State::Quoted]
    }
}

fn scan_part(ctx: &Context<'_>, scratch: &mut Scratch, index: usize) -> Result<Part> {
    let start = index as u64 * ctx.tuning.part;
    let end = ctx.part_end(index);
    let (prev, data, limit) = load(ctx, scratch, start, end)?;
    let rules = ctx.tuning.rules(ctx.f.separator);
    let states = possible_states(index, prev, rules.separator);
    let mut lanes = Vec::with_capacity(states.len());
    if memchr(QUOTE, &data[..limit]).is_none() {
        let plain = scan_plain(data, start, limit, prev, rules);
        if states.len() == 3 {
            lanes.push((State::Text, plain.clone()));
        }
        lanes.push((states[0], plain));
        if index != 0 {
            lanes.push((
                State::Quoted,
                Lane {
                    end: State::Quoted,
                    ..Lane::default()
                },
            ));
        }
    } else {
        for &state in states {
            lanes.push((state, scan_lane(data, start, limit, state, prev, rules)));
        }
    }
    Ok(Part { end, lanes })
}

struct Joiner {
    next: usize,
    pending: BTreeMap<usize, Part>,
    state: State,
    open: Option<u64>,
    /// The part the quote at `open` is in.
    open_part: usize,
    rows: u64,
    last_end: u64,
    last_mark: u64,
    last_mark_place: u64,
    fresh: Vec<Mark>,
}

impl Joiner {
    fn new() -> Self {
        Self {
            next: 0,
            pending: BTreeMap::new(),
            state: State::Start,
            open: None,
            open_part: 0,
            rows: 0,
            last_end: 0,
            last_mark: 0,
            last_mark_place: 0,
            fresh: Vec::new(),
        }
    }

    /// Joins the parts that are ready, in order, and tells the map.
    fn drain(&mut self, ctx: &Context<'_>, scratch: &mut Scratch) -> Result<()> {
        while self.next < ctx.parts {
            let index = self.next;
            let Some(part) = self.pending.get(&index) else {
                break;
            };
            let end = part.end;
            let lane = part
                .lanes
                .iter()
                .find(|(state, _)| *state == self.state)
                .map(|(_, lane)| lane.clone())
                .ok_or_else(|| Error::Damaged("the scan lost its place".into()))?;
            if let (State::Quoted, Some(open)) = (self.state, self.open)
                && lane.exit.unwrap_or(end - 1) - open > ctx.tuning.cap
            {
                self.rescan(open, ctx, scratch)?;
                continue;
            }
            self.apply(&lane, index, ctx);
            self.next = index + 1;
            self.prune();
        }
        self.publish(ctx);
        Ok(())
    }

    /// A quote carried over was found to be text: scan the part it is in
    /// again from after it, then go on from the part after.
    fn rescan(&mut self, open: u64, ctx: &Context<'_>, scratch: &mut Scratch) -> Result<()> {
        let part = self.open_part;
        let (_, data, limit) = load(ctx, scratch, open + 1, ctx.part_end(part))?;
        let rules = ctx.tuning.rules(ctx.f.separator);
        let lane = scan_lane(data, open + 1, limit, State::Text, QUOTE, rules);
        self.apply(&lane, part, ctx);
        self.next = part + 1;
        self.prune();
        Ok(())
    }

    fn apply(&mut self, lane: &Lane, index: usize, ctx: &Context<'_>) {
        let before = self.rows;
        // A row end at the very end of the data starts no row.
        for &(rows, place) in lane
            .marks
            .iter()
            .filter(|(_, place)| *place < ctx.f.units())
        {
            self.fresh.push(Mark {
                row: before + rows,
                offset: ctx.f.offset(place),
            });
            self.last_mark = before + rows;
            self.last_mark_place = place;
        }
        self.rows += lane.rows;
        if let Some(end) = lane.last_end {
            self.last_end = end;
        }
        // A part with fewer rows than the gap between marks would leave
        // stretches of the file without one.
        let long = self.rows >= self.last_mark + ctx.tuning.every
            || self.last_end >= self.last_mark_place + ctx.tuning.span;
        if long && self.rows > self.last_mark && self.last_end < ctx.f.units() {
            self.fresh.push(Mark {
                row: self.rows,
                offset: ctx.f.offset(self.last_end),
            });
            self.last_mark = self.rows;
            self.last_mark_place = self.last_end;
        }
        self.state = lane.end;
        if lane.end == State::Quoted {
            if lane.open.is_some() {
                self.open = lane.open;
                self.open_part = index;
            }
        } else {
            self.open = None;
        }
    }

    /// Parts before the quote still open are not needed again.
    fn prune(&mut self) {
        let keep = match (self.state, self.open) {
            (State::Quoted, Some(_)) => self.open_part + 1,
            _ => self.next,
        };
        // Usually only one part is retired. Keep the tree's storage for
        // subsequent parts instead of splitting it at each step.
        let keep = keep.min(self.next);
        while self
            .pending
            .first_key_value()
            .is_some_and(|(&i, _)| i < keep)
        {
            self.pending.pop_first();
        }
    }

    fn publish(&mut self, ctx: &Context<'_>) {
        if !self.fresh.is_empty() {
            let mut marks = ctx
                .map
                .marks
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            marks.append(&mut self.fresh);
        }
        // Rows count once the quote in progress, if any, is settled.
        ctx.map.rows.store(self.rows, Ordering::Relaxed);
        let reached = if self.next >= ctx.parts {
            ctx.f.data_end
        } else {
            ctx.f.offset(self.next as u64 * ctx.tuning.part)
        };
        ctx.map.scanned.store(reached, Ordering::Relaxed);
        if self.next >= ctx.parts {
            let partial = u64::from(ctx.f.units() > self.last_end);
            ctx.map.total.store(self.rows + partial, Ordering::Release);
        }
    }
}

/// Reads the file once and makes the map. `tick` is called a few times a
/// second on the calling thread while others work.
pub(super) fn build(
    source: &Source,
    f: Format,
    tuning: Tuning,
    map: &Map,
    cancel: &Cancel,
    tick: &mut dyn FnMut(),
) -> Result<()> {
    map.reset(f.data_start);
    let parts = usize::try_from(f.units().div_ceil(tuning.part.max(1))).unwrap_or(usize::MAX);
    let ctx = Context {
        source,
        f,
        tuning,
        parts,
        map,
    };
    let joiner = Mutex::new(Joiner::new());
    if parts == 0 {
        joiner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .publish(&ctx);
        return Ok(());
    }
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let failure = Mutex::new(None);
    let work = || {
        let mut scratch = Scratch::default();
        while !stop.load(Ordering::Relaxed) && !cancel.is_cancelled() {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= parts {
                break;
            }
            let result = scan_part(&ctx, &mut scratch, index).and_then(|part| {
                let mut joiner = joiner.lock().unwrap_or_else(PoisonError::into_inner);
                joiner.pending.insert(index, part);
                joiner.drain(&ctx, &mut scratch)
            });
            if let Err(error) = result {
                failure
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert(error);
                stop.store(true, Ordering::Relaxed);
            }
        }
    };
    let threads = tuning.threads.clamp(1, parts);
    if threads == 1 && parts == 1 {
        work();
    } else {
        let (done, wait) = mpsc::channel::<()>();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                let done = done.clone();
                let work = &work;
                scope.spawn(move || {
                    work();
                    drop(done);
                });
            }
            drop(done);
            while let Err(mpsc::RecvTimeoutError::Timeout) =
                wait.recv_timeout(Duration::from_millis(100))
            {
                tick();
            }
        });
    }
    if let Some(error) = failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
        return Err(error);
    }
    cancel.check()?;
    Ok(())
}
