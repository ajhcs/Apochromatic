//! Apochromatic's per-window rendering and buffer reuse policies.
use std::time::{Duration, Instant};

/// Ignore one-off paints and cheap redraws. A run of four expensive paints
/// spends at least half of a 60 Hz frame budget on presentation each time.
#[derive(Debug, Default)]
pub struct Demand {
    last: Option<Instant>,
    slow_frames: u8,
}

impl Demand {
    const BUDGET: Duration = Duration::from_millis(8);
    const GAP: Duration = Duration::from_millis(80);

    /// Count only successful, eligible software presents.
    pub fn record(&mut self, start: Instant, finish: Instant) {
        if !self.recent(start) || finish.duration_since(start) < Self::BUDGET {
            self.slow_frames = 0;
        }
        if finish.duration_since(start) >= Self::BUDGET {
            self.slow_frames = self.slow_frames.saturating_add(1);
        }
        self.last = Some(finish);
    }

    /// Check on the next draw so an idle document never wakes a driver.
    pub fn ready(&self, now: Instant) -> bool {
        self.slow_frames >= 4 && self.recent(now)
    }

    fn recent(&self, now: Instant) -> bool {
        self.last.is_some_and(|last| now.duration_since(last) <= Self::GAP)
    }
}

/// Reclaim at least 1 MiB of RGBA pixels, with one third hysteresis to
/// avoid reallocating on every small step during a resize.
pub fn should_shrink(capacity: u64, requested: u64) -> bool {
    let spare = capacity.saturating_sub(requested);
    requested > 0 && spare >= 256 * 1024 && spare >= capacity.div_ceil(3)
}
