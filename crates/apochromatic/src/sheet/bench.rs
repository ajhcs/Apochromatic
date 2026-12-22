//! Scripted scrolling for measuring whole frames, enabled with
//! `APOCHROMATIC_SHEET_BENCH=<how>:<seconds>`, where how is `wheel` (three rows a
//! frame), `page` (a screen a frame, as holding Page Down does) or `drag`
//! (the scrollbar from end to end). It prints the times between frames and
//! ends the program. With `ICED_PRESENT_MODE=immediate` the screen's rate
//! does not hold frames back, so the times are those of the work.

use std::time::{Duration, Instant};

/// Time for the first rows, fonts and the map to arrive.
const SETTLE: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Wait,
    /// Pixels, as the wheel gives them.
    Wheel(f32),
    /// Screens.
    Page,
    /// A place along the scrollbar, from 0 to 1.
    Drag(f64),
}

pub struct Bench {
    how: String,
    active: Duration,
    opened: Instant,
    last: Option<Instant>,
    frames: Vec<f32>,
}

pub fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("APOCHROMATIC_SHEET_BENCH").is_some())
}

impl Bench {
    pub fn from_env() -> Option<Self> {
        let value = std::env::var("APOCHROMATIC_SHEET_BENCH").ok()?;
        let (how, seconds) = value.split_once(':').unwrap_or((&value, "5"));
        Some(Self {
            how: how.to_owned(),
            active: Duration::from_secs_f64(seconds.parse().unwrap_or(5.0_f64).clamp(1.0, 600.0)),
            opened: Instant::now(),
            last: None,
            frames: Vec::new(),
        })
    }

    pub fn frame(&mut self, now: Instant) -> Step {
        let Some(running) = now
            .saturating_duration_since(self.opened)
            .checked_sub(SETTLE)
        else {
            return Step::Wait;
        };
        if let Some(last) = self.last.replace(now) {
            self.frames
                .push(now.saturating_duration_since(last).as_secs_f32() * 1000.0);
        }
        if running >= self.active {
            eprintln!("{}", self.report());
            std::process::exit(0);
        }
        match self.how.as_str() {
            "page" => Step::Page,
            "drag" => Step::Drag(running.as_secs_f64() / self.active.as_secs_f64()),
            "idle" => Step::Wait,
            _ => Step::Wheel(3.0 * super::model::ROW_HEIGHT),
        }
    }

    fn report(&self) -> String {
        let mut sorted = self.frames.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |share: f64| {
            sorted
                .get((sorted.len().saturating_sub(1) as f64 * share).round() as usize)
                .copied()
                .unwrap_or(0.0)
        };
        let over = |limit: f32| sorted.iter().filter(|ms| **ms > limit).count();
        format!(
            "sheet {}: {} frames, median {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.1} ms; {} over 8 ms, {} over 16.7 ms",
            self.how,
            sorted.len(),
            at(0.5),
            at(0.95),
            at(0.99),
            at(1.0),
            over(8.0),
            over(16.7)
        )
    }
}
