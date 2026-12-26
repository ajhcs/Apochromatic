//! Springs, for what glides in a document while it is read, and whole
//! pixels for what must sit still.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

/// How stiff a spring is, and how much of the critical damping it has: at
/// one it goes straight to its target, below it overshoots a little.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub stiffness: f32,
    pub damping: f32,
}

impl Motion {
    /// Where a spring `offset` from its target and moving at `velocity` is
    /// after `seconds`, and how fast it moves then. This is the exact
    /// answer rather than small steps toward it, so the path does not
    /// depend on how often the screen is drawn.
    fn after(self, offset: f32, velocity: f32, seconds: f32) -> (f32, f32) {
        let natural = self.stiffness.sqrt();
        let decay = self.damping * natural;
        let turn = natural * (1.0 - self.damping * self.damping).max(0.0).sqrt();
        let left = (-decay * seconds).exp();
        let sway = (turn * seconds).cos();
        // Tends to the time itself as the spring stops swinging.
        let swing = if turn > 1e-3 {
            (turn * seconds).sin() / turn
        } else {
            seconds
        };
        (
            left * (offset * sway + (velocity + decay * offset) * swing),
            left * (velocity * sway - (self.stiffness * offset + decay * velocity) * swing),
        )
    }

    /// For position and size.
    pub const DEFAULT_SPATIAL: Motion = Motion {
        stiffness: 380.0,
        damping: 0.8,
    };
    /// For color and opacity.
    pub const DEFAULT_EFFECTS: Motion = Motion {
        stiffness: 1600.0,
        damping: 1.0,
    };
}

static REDUCED: AtomicBool = AtomicBool::new(false);

/// Makes every spring jump straight to its target.
pub fn set_reduced(reduced: bool) {
    REDUCED.store(reduced, Ordering::Relaxed);
}

pub fn reduced() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

/// Physical pixels to a logical one, as last heard: 1.0 until a window
/// reports another.
static SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Notes how many physical pixels a logical one spans, so
/// elements can be placed on whole ones.
pub fn set_scale_factor(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        SCALE.store(scale.to_bits(), Ordering::Relaxed);
    }
}

/// `offset`, in logical pixels, moved to the nearest whole physical
/// pixel. Text is drawn on whole pixels, its rows cut down to the pixel
/// above, while shapes are drawn between them; an element placed at a
/// fraction would have its text off its shapes by a pixel.
pub fn snap(offset: f32) -> f32 {
    let scale = f32::from_bits(SCALE.load(Ordering::Relaxed));
    (offset * scale).round() / scale
}

/// The least length of whole physical pixels that has room for `length`, but
/// for what comes of rounding.
pub fn snap_up(length: f32) -> f32 {
    let scale = f32::from_bits(SCALE.load(Ordering::Relaxed));
    (length * scale - 0.01).ceil() / scale
}

/// Frames longer than this (a stall or a hidden window) are cut short.
const LONGEST_FRAME: f32 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    motion: Motion,
    /// How close counts as arrived, in the value's units.
    precision: f32,
    last: Option<Instant>,
}

impl Spring {
    pub fn new(value: f32, motion: Motion) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            motion,
            precision: 0.01,
            last: None,
        }
    }

    pub fn precision(mut self, precision: f32) -> Self {
        self.precision = precision;
        self
    }

    pub fn go_to(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            if reduced() {
                self.jump_to(target);
            }
        }
    }

    pub fn jump_to(&mut self, target: f32) {
        self.target = target;
        self.value = target;
        self.velocity = 0.0;
        self.last = None;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < self.precision && self.velocity.abs() < self.precision
    }

    /// Advances to `now`. Returns whether the spring still moves.
    pub fn advance(&mut self, now: Instant) -> bool {
        if reduced() || self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            self.last = None;
            return false;
        }
        let Some(last) = self.last.replace(now) else {
            // The first frame only starts the clock.
            return true;
        };
        let elapsed = now
            .saturating_duration_since(last)
            .as_secs_f32()
            .min(LONGEST_FRAME);
        let (offset, velocity) =
            self.motion
                .after(self.value - self.target, self.velocity, elapsed);
        self.value = self.target + offset;
        self.velocity = velocity;
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            self.last = None;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(spring: &mut Spring, seconds: f32) -> f32 {
        let start = Instant::now();
        let mut peak = spring.value;
        let mut frame = 0;
        spring.advance(start);
        while frame < (seconds * 120.0) as u32 {
            frame += 1;
            let now = start + Duration::from_secs_f32(frame as f32 / 120.0);
            spring.advance(now);
            peak = peak.max(spring.value);
        }
        peak
    }

    #[test]
    fn springs_follow_the_same_path_at_different_refresh_rates() {
        for damping in [0.6, 1.0] {
            let motion = Motion {
                damping,
                stiffness: 800.0,
            };
            let single = motion.after(1.0, -2.0, 1.0 / 30.0);
            let mut split = (1.0, -2.0);
            for _ in 0..4 {
                split = motion.after(split.0, split.1, 1.0 / 120.0);
            }
            assert!((single.0 - split.0).abs() < 1e-5);
            assert!((single.1 - split.1).abs() < 1e-4);
        }
    }

    #[test]
    fn offsets_snap_to_whole_physical_pixels() {
        assert_eq!(snap(0.3), 0.0);
        assert_eq!(snap(-0.3), 0.0);
        assert_eq!(snap(-0.7), -1.0);
        assert_eq!(snap(12.6), 13.0);
    }

    #[test]
    fn spatial_springs_overshoot_and_settle() {
        let mut spring = Spring::new(0.0, Motion::DEFAULT_SPATIAL);
        spring.go_to(1.0);
        let peak = run(&mut spring, 1.0);
        assert!(peak > 1.01, "a spatial spring bounces, peak {peak}");
        assert!(spring.is_settled());
        assert_eq!(spring.value, 1.0);
    }

    #[test]
    fn effects_springs_do_not_overshoot() {
        let mut spring = Spring::new(0.0, Motion::DEFAULT_EFFECTS).precision(0.001);
        spring.go_to(1.0);
        let peak = run(&mut spring, 1.0);
        assert!(peak <= 1.0 + 1e-3, "peak {peak}");
        assert!(spring.is_settled());
    }

    #[test]
    fn settled_springs_stop_asking_for_frames() {
        let mut spring = Spring::new(4.0, Motion::DEFAULT_SPATIAL);
        assert!(!spring.advance(Instant::now()));
        spring.jump_to(2.0);
        assert!(!spring.advance(Instant::now()));
        assert_eq!(spring.value, 2.0);
    }
}
