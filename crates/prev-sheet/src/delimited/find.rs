//! Searching: the file is cut into jobs at marks of the map, several are
//! searched at once, and the hits are handed over in order.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use super::DelimitedSheet;
use super::cursor::{Cursor, Scratch, Term};
use super::map::Mark;
use super::text::{Encoding, Matcher, Sink};
use crate::{Cancel, Hit, Query, Result, Row};

/// Rows up to this many units are looked at as a whole first.
const ROW_WINDOW: usize = 4 << 20;
/// How much of one cell is searched, in characters.
const CELL_CHARS: usize = 1 << 20;
const BATCH: usize = 4096;

struct Job {
    start: Mark,
    /// Where the next job starts; none for the last.
    end: Option<u64>,
}

fn jobs(marks: &[Mark], size: u64) -> Vec<Job> {
    let mut jobs = Vec::new();
    let mut i = 0;
    while i < marks.len() {
        let start = marks[i];
        let mut j = i + 1;
        while j < marks.len() && marks[j].offset - start.offset < size {
            j += 1;
        }
        jobs.push(Job {
            start,
            end: marks.get(j).map(|mark| mark.offset),
        });
        i = j;
    }
    jobs
}

impl DelimitedSheet {
    pub(super) fn find_hits(
        &self,
        query: &Query,
        cancel: &Cancel,
        found: &mut dyn FnMut(&[Hit]),
    ) -> Result<()> {
        let utf8 = self.f.encoding == Encoding::Utf8;
        let Some(matcher) = Matcher::new(&query.text, query.match_case, utf8) else {
            return Ok(());
        };
        let jobs = jobs(&self.map.marks(), self.tuning.job);
        let threads = self.tuning.threads.clamp(1, jobs.len().max(1));
        if jobs.len() <= 1 || threads == 1 {
            let mut scratch = self.take_scratch();
            let mut batch = Vec::with_capacity(BATCH);
            let mut result = Ok(());
            for job in &jobs {
                result = self.run_job(job, &matcher, cancel, &mut scratch, &mut |hit| {
                    batch.push(hit);
                    if batch.len() == BATCH {
                        found(&batch);
                        batch.clear();
                    }
                });
                if result.is_err() {
                    break;
                }
            }
            self.give_scratch(scratch);
            if result.is_ok() && !batch.is_empty() {
                found(&batch);
            }
            return result;
        }
        self.find_parallel(&jobs, threads, &matcher, cancel, found)
    }

    fn find_parallel(
        &self,
        jobs: &[Job],
        threads: usize,
        matcher: &Matcher,
        cancel: &Cancel,
        found: &mut dyn FnMut(&[Hit]),
    ) -> Result<()> {
        // Jobs finished out of order wait here until it is their turn.
        let slots: Mutex<Vec<Option<Vec<Hit>>>> = Mutex::new(vec![None; jobs.len()]);
        let changed = Condvar::new();
        let emitted = AtomicUsize::new(0);
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let failure = Mutex::new(None);
        // Hits are not collected for jobs too far ahead of the one handed over.
        let ahead = threads * 2;
        let work = || {
            let mut scratch = Scratch::default();
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= jobs.len() {
                    break;
                }
                let mut slots_lock = slots.lock().unwrap_or_else(PoisonError::into_inner);
                while index >= emitted.load(Ordering::Relaxed) + ahead
                    && !stop.load(Ordering::Relaxed)
                {
                    slots_lock = changed
                        .wait_timeout(slots_lock, Duration::from_millis(50))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
                drop(slots_lock);
                if stop.load(Ordering::Relaxed) || cancel.is_cancelled() {
                    break;
                }
                let mut hits = Vec::new();
                match self.run_job(&jobs[index], matcher, cancel, &mut scratch, &mut |hit| {
                    hits.push(hit)
                }) {
                    Ok(()) => {
                        slots.lock().unwrap_or_else(PoisonError::into_inner)[index] = Some(hits);
                    }
                    Err(error) => {
                        failure
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .get_or_insert(error);
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                changed.notify_all();
            }
            changed.notify_all();
        };
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(work);
            }
            for index in 0..jobs.len() {
                let hits = loop {
                    let mut slots_lock = slots.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(hits) = slots_lock[index].take() {
                        break Some(hits);
                    }
                    if stop.load(Ordering::Relaxed) || cancel.is_cancelled() {
                        break None;
                    }
                    drop(
                        changed
                            .wait_timeout(slots_lock, Duration::from_millis(50))
                            .unwrap_or_else(PoisonError::into_inner),
                    );
                };
                let Some(hits) = hits else {
                    stop.store(true, Ordering::Relaxed);
                    break;
                };
                emitted.store(index + 1, Ordering::Relaxed);
                changed.notify_all();
                for batch in hits.chunks(BATCH) {
                    found(batch);
                }
            }
            stop.store(true, Ordering::Relaxed);
            changed.notify_all();
        });
        if let Some(error) = failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
            return Err(error);
        }
        cancel.check()
    }

    /// Searches the rows from `job.start` to the start of the next job.
    fn run_job(
        &self,
        job: &Job,
        matcher: &Matcher,
        cancel: &Cancel,
        scratch: &mut Scratch,
        out: &mut dyn FnMut(Hit),
    ) -> Result<()> {
        let mut sink = Sink::new(CELL_CHARS);
        let mut folded = String::new();
        let stop = job.end.map(|offset| self.f.coord(offset));
        let mut cursor = Cursor::new(&self.source, self.f, job.start.offset, scratch);
        let mut row: Row = job.start.row;
        let mut steps = 0_u32;
        while cursor.row_ready()? && stop.is_none_or(|stop| cursor.at() < stop) {
            if steps.is_multiple_of(64) {
                cancel.check()?;
            }
            steps = steps.wrapping_add(1);
            if let Some(extent) = cursor.row_extent(ROW_WINDOW)?
                && !matcher.may_match(cursor.raw(extent.clone()))
            {
                cursor.set(extent.end);
                row += 1;
                continue;
            }
            let mut column = 0;
            loop {
                sink.reset();
                let term = cursor.field(Some(&mut sink))?;
                if matcher.is_match(&sink.text, &mut folded) {
                    out(Hit { row, column });
                }
                column = column.saturating_add(1);
                if term != Term::Separator {
                    break;
                }
            }
            row += 1;
        }
        Ok(())
    }
}
