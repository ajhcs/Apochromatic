//! Expressive springs with the closed-form solver from al1h3n/liquid-rust,
//! src/motion.rs at e5558cea. See ../LICENSE-liquid-rust (MIT).
//! Our motion tokens specify stiffness and damping ratio directly.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

/// Stiffness and damping ratio of a spring, from the M3 motion tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub stiffness: f32,
    pub damping: f32,
}

impl Motion {
    /// Advances displacement `x0` and velocity `v0` by `t` seconds, returning the new
    /// displacement and velocity.
    fn solve(self, x0: f32, v0: f32, t: f32) -> (f32, f32) {
        let w0 = self.stiffness.sqrt();
        let zeta = self.damping;
        if zeta < 1.0 {
            let a = zeta * w0;
            let wd = w0 * (1.0 - zeta * zeta).sqrt();
            let (s, c) = (wd * t).sin_cos();
            let e = (-a * t).exp();
            let b = (v0 + a * x0) / wd;
            (e * (x0 * c + b * s), e * (v0 * c - (x0 * wd + a * b) * s))
        } else if zeta == 1.0 {
            let e = (-w0 * t).exp();
            let b = v0 + w0 * x0;
            (e * (x0 + b * t), e * (v0 - w0 * b * t))
        } else {
            let q = (zeta * zeta - 1.0).sqrt();
            let (r1, r2) = (-w0 * (zeta - q), -w0 * (zeta + q));
            let c2 = (v0 - r1 * x0) / (r2 - r1);
            let c1 = x0 - c2;
            let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
            (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
        }
    }

    /// Expressive spatial springs overshoot a little; use them for
    /// position, size and shape.
    pub const FAST_SPATIAL: Motion = Motion {
        stiffness: 800.0,
        damping: 0.6,
    };
    pub const DEFAULT_SPATIAL: Motion = Motion {
        stiffness: 380.0,
        damping: 0.8,
    };
    /// Effects springs never overshoot; use them for color and opacity.
    pub const FAST_EFFECTS: Motion = Motion {
        stiffness: 3800.0,
        damping: 1.0,
    };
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

/// Notes how many physical pixels a logical one spans, so moving
/// elements step by whole physical pixels. Elements that move learn it
/// from a window's Rescaled event; an app knowing it sooner can say.
pub fn set_scale_factor(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        SCALE.store(scale.to_bits(), Ordering::Relaxed);
    }
}

/// `offset`, in logical pixels, moved to the nearest whole physical
/// pixel. Text is drawn on whole pixels, its rows cut down to the pixel
/// above, while shapes are drawn between them; an element moved by a
/// fraction would have its text hop a pixel against its shapes, most
/// visibly as a spring settles.
pub fn snap(offset: f32) -> f32 {
    let scale = f32::from_bits(SCALE.load(Ordering::Relaxed));
    (offset * scale).round() / scale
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

    pub fn set_motion(&mut self, motion: Motion) {
        self.motion = motion;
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
                .solve(self.value - self.target, self.velocity, elapsed);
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
        for damping in [0.6, 1.0, 1.2] {
            let motion = Motion {
                damping,
                stiffness: 800.0,
            };
            let single = motion.solve(1.0, -2.0, 1.0 / 30.0);
            let mut split = (1.0, -2.0);
            for _ in 0..4 {
                split = motion.solve(split.0, split.1, 1.0 / 120.0);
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
        let mut spring = Spring::new(0.0, Motion::FAST_SPATIAL);
        spring.go_to(1.0);
        let peak = run(&mut spring, 1.0);
        assert!(peak > 1.02, "expressive springs bounce, peak {peak}");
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
