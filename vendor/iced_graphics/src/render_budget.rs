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
    /// A frame that changes nothing takes less, even in the largest windows.
    const PAINTED: Duration = Duration::from_millis(1);

    /// Count only successful, eligible software presents. Says whether this
    /// one was slow, which is reason enough while the user scrolls or zooms.
    /// A frame that changed nothing says nothing about the cost of painting.
    pub fn record(&mut self, start: Instant, finish: Instant) -> bool {
        let cost = finish.duration_since(start);
        if cost < Self::PAINTED {
            return false;
        }
        let slow = cost >= Self::BUDGET;
        if !slow || !self.recent(start) {
            self.slow_frames = 0;
        }
        if slow {
            self.slow_frames = self.slow_frames.saturating_add(1);
        }
        self.last = Some(finish);
        slow
    }

    /// Check on the next draw so an idle document never wakes a driver.
    pub fn ready(&self, now: Instant) -> bool {
        self.slow_frames >= 4 && self.recent(now)
    }

    fn recent(&self, now: Instant) -> bool {
        self.last.is_some_and(|last| now.duration_since(last) <= Self::GAP)
    }
}

/// Keeps software frames that follow each other to the rate of the display.
/// Presenting on the CPU does not wait for it, so an animation would draw
/// thousands of frames a second.
#[derive(Debug, Default)]
pub struct Pace {
    last: Option<Instant>,
    /// Frames in a row that came sooner than the display shows them.
    early: u8,
}

impl Pace {
    /// A few quick frames follow each other while a document opens. To wait
    /// after those would hold up the pages that arrive meanwhile.
    const BURST: u8 = 6;

    /// How long to wait after a frame was shown at `now`, which leaves the
    /// frame itself on time. One that comes later than a refresh after the
    /// last has nothing to wait for.
    pub fn after(&mut self, now: Instant, refresh: Duration) -> Duration {
        let due = self.last.map_or(now, |last| last + refresh);
        // Never more than one refresh, also after the display changed.
        let wait = due.saturating_duration_since(now).min(refresh);
        if wait.is_zero() {
            self.early = 0;
        } else if self.early < Self::BURST {
            self.early += 1;
            self.last = Some(now);
            return Duration::ZERO;
        }
        self.last = Some(now + wait);
        wait
    }
}

/// Reclaim at least 1 MiB of RGBA pixels, with one third hysteresis to
/// avoid reallocating on every small step during a resize.
pub fn should_shrink(capacity: u64, requested: u64) -> bool {
    let spare = capacity.saturating_sub(requested);
    requested > 0 && spare >= 256 * 1024 && spare >= capacity.div_ceil(3)
}

/// Apochromatic: check Linux device access without opening a device or
/// loading a graphics library. Leave inconclusive checks to the driver.
/// The caller supplies the device directory (normally `/dev`).
#[cfg(target_os = "linux")]
pub fn hardware_possible(dev: &std::path::Path) -> bool {
    use rustix::fs::{Access, AtFlags, CWD, accessat};
    use rustix::io::Errno;
    use std::io::ErrorKind;
    use std::path::Path;

    fn numbered(name: &str, prefix: &str) -> bool {
        name.strip_prefix(prefix).is_some_and(|suffix| {
            !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
        })
    }

    fn available(dir: &Path, matches: fn(&str) -> bool) -> bool {
        let mut entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => return error.kind() != ErrorKind::NotFound,
        };
        entries.any(|entry| {
            let Ok(entry) = entry else {
                return true;
            };
            if !entry.file_name().to_str().is_some_and(matches) {
                return false;
            }
            // Ask the kernel about effective credentials, including ACLs.
            // A positive result is only a hint. wgpu still validates the adapter.
            !matches!(
                accessat(
                    CWD,
                    entry.path(),
                    Access::READ_OK | Access::WRITE_OK,
                    AtFlags::EACCESS,
                ),
                Err(Errno::ACCESS | Errno::NOENT)
            )
        })
    }

    available(&dev.join("dri"), |name| {
        numbered(name, "renderD") || numbered(name, "card")
    }) || available(dev, |name| {
        numbered(name, "nvidia")
            || numbered(name, "mali")
            || matches!(name, "dxg" | "kgsl-3d0" | "galcore" | "vchiq")
    })
}
