//! When a number that is sampled again and again has come to rest.
//!
//! A flat stretch alone proves nothing: the app and the graphics driver give
//! memory back in steps, seconds apart, and are flat in between. So nothing
//! counts as settled before the last step that is known to come, `not_before`.

/// A sample: seconds since the event, and the number.
pub type Sample = (f64, f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    /// Seconds after the event in which nothing counts as settled.
    pub not_before: f64,
    /// How long it has to stay flat, in seconds.
    pub flat: f64,
    /// What counts as flat: highest less lowest, as a share of the highest.
    pub within: f64,
    /// When to give up, in seconds.
    pub most: f64,
}

/// After a launch or a document that opened. Within 0.4 % of what a 30 s wait
/// gives, but for a driver that gave 7 % back after 17 s once in 38 times,
/// which a fixed wait of 8 s misses as well.
pub const OPENED: Rule = Rule {
    not_before: 2.0,
    flat: 1.0,
    within: 0.005,
    most: 30.0,
};

/// After a document closed. `rest.rs` of the app frees 2 s later and once
/// more 8 s after that, and the graphics driver in between: flat stretches of
/// 4 s with three to seven times the final memory. A last step came as late
/// as 13.9 s, so there is nothing to win by looking earlier.
pub const CLOSED: Rule = Rule {
    not_before: 16.0,
    ..OPENED
};
/// Between two samples, in seconds.
pub const EVERY: f64 = 0.1;

impl Rule {
    /// Waits for as long as it says, whatever the samples do.
    pub const fn fixed(seconds: f64) -> Self {
        Self {
            not_before: seconds,
            flat: 0.0,
            within: f64::INFINITY,
            most: seconds,
        }
    }

    /// Whether the last sample ends the wait, and how.
    pub fn ended(&self, samples: &[Sample]) -> Option<End> {
        let &(now, _) = samples.last()?;
        // Samples come a little late, never early; the sum of them may not add
        // up to the last digit.
        const SLACK: f64 = 1e-6;
        let from = now - self.flat;
        let covered = samples[0].0 <= from + SLACK;
        let (low, high) = samples
            .iter()
            .rev()
            .take_while(|(at, _)| *at >= from - EVERY / 2.0)
            .fold((f64::INFINITY, 0.0_f64), |(low, high), (_, value)| {
                (low.min(*value), high.max(*value))
            });
        if now + SLACK >= self.not_before && covered && high - low <= self.within * high {
            return Some(End::Settled);
        }
        (now + SLACK >= self.most).then_some(End::TimedOut)
    }

    /// Where a whole history would have ended: the sample, and how.
    pub fn replay(&self, history: &[Sample]) -> Option<(Sample, End)> {
        (1..=history.len()).find_map(|n| Some((history[n - 1], self.ended(&history[..n])?)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Settled,
    TimedOut,
}

#[cfg(test)]
mod tests {
    use super::*;

    const EAGER: Rule = Rule {
        not_before: 1.0,
        flat: 1.0,
        within: 0.005,
        most: 30.0,
    };

    /// One sample each 100 ms, of what `value` gives for the time.
    fn history(seconds: f64, value: impl Fn(f64) -> f64) -> Vec<Sample> {
        let count = (seconds / EVERY).round() as usize;
        (0..=count)
            .map(|n| n as f64 * EVERY)
            .map(|at| (at, value(at)))
            .collect()
    }

    #[test]
    fn a_number_that_never_moves_settles_at_the_earliest_time() {
        let ((at, value), end) = EAGER.replay(&history(5.0, |_| 20.0)).unwrap();
        assert_eq!((value, end), (20.0, End::Settled));
        assert!((at - 1.0).abs() < 0.01, "{at}");
    }

    #[test]
    fn a_falling_number_settles_once_flat() {
        let falls = history(20.0, |at| 20.0 + (30.0 - 10.0 * at).max(0.0));
        let ((at, value), _) = EAGER.replay(&falls).unwrap();
        assert_eq!(value, 20.0);
        assert!((3.9..4.3).contains(&at), "{at}");
    }

    /// A picture that was closed, as recorded with an older build.
    fn closed(at: f64) -> f64 {
        match at {
            _ if at < 2.1 => 73.3,
            _ if at < 6.4 => 63.3,
            _ if at < 10.1 => 29.3,
            _ if at < 13.8 => 28.3,
            _ => 12.3,
        }
    }

    #[test]
    fn a_false_plateau_fools_a_rule_that_does_not_know_of_the_next_step() {
        let ((at, value), end) = EAGER.replay(&history(30.0, closed)).unwrap();
        assert_eq!((value, end), (73.3, End::Settled));
        assert!(at < 2.0);
    }

    #[test]
    fn a_false_plateau_is_waited_out_by_a_rule_that_does() {
        let ((_, value), end) = CLOSED.replay(&history(30.0, closed)).unwrap();
        assert_eq!((value, end), (12.3, End::Settled));
    }

    #[test]
    fn a_number_that_keeps_moving_times_out() {
        let ((at, _), end) = EAGER.replay(&history(40.0, |at| 20.0 + at)).unwrap();
        assert_eq!(end, End::TimedOut);
        assert!((at - 30.0).abs() < 0.01, "{at}");
        // A history that ends too early says nothing.
        assert_eq!(EAGER.replay(&history(10.0, |at| 20.0 + at)), None);
    }

    #[test]
    fn a_single_jump_starts_the_flat_stretch_anew() {
        let spike = |at: f64| {
            if (1.45..1.55).contains(&at) {
                21.0
            } else {
                20.0
            }
        };
        let rule = Rule {
            not_before: 2.0,
            ..EAGER
        };
        let ((at, _), _) = rule.replay(&history(9.0, spike)).unwrap();
        assert!((at - 2.6).abs() < 0.01, "{at}");
    }

    #[test]
    fn a_fixed_wait_ends_on_time_whatever_happens() {
        let rule = Rule::fixed(8.0);
        let ((at, _), end) = rule.replay(&history(20.0, |at| at * at)).unwrap();
        assert_eq!(end, End::Settled);
        assert!((at - 8.0).abs() < 0.01, "{at}");
    }
}
