//! Rows of different sizes, found by reading on from the nearest place where
//! one is known to begin.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::Instant;

use crate::{Cancel, Count, Result, Row};

/// Goes through rows from front to back.
pub(crate) trait Walk {
    type Place: Copy;

    fn place(&self) -> Self::Place;

    /// How many bytes lie before that place.
    fn reached(&self) -> u64;

    /// Passes over a row. False if there is no whole one.
    fn skip(&mut self) -> Result<bool>;

    /// Whether the rows end where the file says they do, once `skip` or
    /// `read` has said there are no more.
    fn ended_well(&self) -> bool {
        true
    }

    /// Reads a row into `row`. False if there is no whole one.
    fn read(&mut self, row: &mut [u8]) -> Result<bool>;
}

pub(crate) struct Marks<P> {
    places: RwLock<Vec<(Row, P)>>,
    /// Rows between marks.
    gap: u64,
    /// Bytes in which the rows lie.
    len: u64,
    /// Rows once they are counted, else `u64::MAX`.
    total: AtomicU64,
    /// How far into those bytes the marks reach.
    reached: AtomicU64,
    ended_well: AtomicBool,
    building: Mutex<()>,
}

impl<P: Copy> Marks<P> {
    pub fn new(first: P, gap: u64, len: u64) -> Self {
        Self {
            places: RwLock::new(vec![(0, first)]),
            gap: gap.max(1),
            len: len.max(1),
            total: AtomicU64::new(u64::MAX),
            reached: AtomicU64::new(0),
            ended_well: AtomicBool::new(true),
            building: Mutex::new(()),
        }
    }

    pub fn gap(&self) -> u64 {
        self.gap
    }

    pub fn total(&self) -> Option<u64> {
        Some(self.total.load(Ordering::Acquire)).filter(|&total| total != u64::MAX)
    }

    /// False if damage was found in place of a row or of the end.
    pub fn ended_well(&self) -> bool {
        self.ended_well.load(Ordering::Relaxed)
    }

    pub fn nearest(&self, row: Row) -> (Row, P) {
        let places = self.places.read().unwrap_or_else(PoisonError::into_inner);
        places[places.partition_point(|place| place.0 <= row).max(1) - 1]
    }

    pub fn progress(&self) -> f32 {
        if self.total().is_some() {
            return 1.0;
        }
        self.reached.load(Ordering::Relaxed) as f32 / self.len as f32
    }

    /// The number of rows: counted, or from `said`, or from the size of those
    /// passed so far, or else from `usual`, the bytes one may have.
    pub fn count(&self, said: Option<u64>, usual: u64) -> Count {
        if let Some(total) = self.total() {
            return Count::Exact(total);
        }
        let last = self.nearest(Row::MAX).0;
        let guess = said.unwrap_or_else(|| {
            let reached = self.reached.load(Ordering::Relaxed);
            if last > 0 && reached > 0 {
                (u128::from(last) * u128::from(self.len) / u128::from(reached)) as u64
            } else {
                self.len / usual.max(1)
            }
        });
        Count::Estimate(guess.max(last))
    }

    /// Goes through all rows, at most `limit`, and leaves marks.
    pub fn map<W: Walk<Place = P>>(
        &self,
        limit: Option<u64>,
        cancel: &Cancel,
        tick: &mut dyn FnMut(),
        walk: impl FnOnce(P) -> Result<W>,
    ) -> Result<()> {
        let _building = self.building.lock().unwrap_or_else(PoisonError::into_inner);
        if self.total().is_some() {
            return Ok(());
        }
        let limit = limit.unwrap_or(u64::MAX);
        let (mut row, place) = self.nearest(Row::MAX);
        let mut walk = walk(place)?;
        let mut last = Instant::now();
        while row < limit && walk.skip()? {
            row += 1;
            if row.is_multiple_of(self.gap) {
                cancel.check()?;
                self.places
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((row, walk.place()));
                self.reached.store(walk.reached(), Ordering::Relaxed);
                if last.elapsed().as_millis() >= 100 {
                    last = Instant::now();
                    tick();
                }
            }
        }
        self.ended_well
            .store(row == limit || walk.ended_well(), Ordering::Relaxed);
        self.total.store(row, Ordering::Release);
        Ok(())
    }

    /// Calls `each` with the bytes of `rows`, `width` for each, and returns
    /// the row after the last there is.
    pub fn rows<W: Walk<Place = P>>(
        &self,
        rows: Range<Row>,
        width: usize,
        cancel: &Cancel,
        each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
        walk: impl FnOnce(P) -> Result<W>,
    ) -> Result<Row> {
        let end = rows.end.min(self.total().unwrap_or(u64::MAX));
        if rows.start >= end {
            return Ok(end);
        }
        let (mut at, place) = self.nearest(rows.start);
        let mut walk = walk(place)?;
        let mut row = vec![0; width];
        while at < end {
            if at.is_multiple_of(64) {
                cancel.check()?;
            }
            if at < rows.start {
                if !walk.skip()? {
                    return Ok(at);
                }
            } else if walk.read(&mut row)? {
                each(at, &row)?;
            } else {
                return Ok(at);
            }
            at += 1;
        }
        Ok(end)
    }
}
