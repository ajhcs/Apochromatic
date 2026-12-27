//! How sure a comparison is, and when there have been enough runs.

/// The half width of a 95 % interval in standard errors, for `n` values.
fn t95(n: usize) -> f64 {
    const T: [f64; 15] = [
        12.71, 4.30, 3.18, 2.78, 2.57, 2.45, 2.36, 2.31, 2.26, 2.23, 2.20, 2.18, 2.16, 2.14, 2.13,
    ];
    match n {
        0 | 1 => f64::INFINITY,
        _ => T.get(n - 2).copied().unwrap_or(2.0),
    }
}

/// A geometric mean and the factor it may be off by, either way.
#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    pub mean: f64,
    pub off: f64,
}

impl Estimate {
    pub fn of(values: &[f64]) -> Self {
        let n = values.len() as f64;
        let logs = || values.iter().map(|value| value.max(1e-9).ln());
        let mean = logs().sum::<f64>() / n;
        let variance = logs().map(|log| (log - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
        Self {
            mean: mean.exp(),
            off: (t95(values.len()) * (variance / n).sqrt()).exp(),
        }
    }

    /// Of `values` against `base`, run by run: what slows both cancels out.
    pub fn of_pairs(base: &[f64], values: &[f64]) -> Self {
        let ratios: Vec<f64> = base.iter().zip(values).map(|(a, b)| b / a).collect();
        Self::of(&ratios)
    }

    /// Whether the interval is no wider than `share` each way. The size of the
    /// difference has no say: to stop as soon as one shows finds some that
    /// are not there.
    pub fn is_within(&self, share: f64) -> bool {
        self.off <= 1.0 + share
    }

    pub fn is_different(&self) -> bool {
        self.mean > self.off || self.mean < 1.0 / self.off
    }

    /// Such as `-12.3 % (-14.0 to -10.6)`, and `~` ahead where it may be none.
    pub fn as_change(&self) -> String {
        let percent = |ratio: f64| (ratio - 1.0) * 100.0;
        if !self.off.is_finite() {
            return format!("{:+.1} % (one run)", percent(self.mean));
        }
        format!(
            "{}{:+.1} % ({:+.1} to {:+.1})",
            if self.is_different() { "" } else { "~" },
            percent(self.mean),
            percent(self.mean / self.off),
            percent(self.mean * self.off)
        )
    }
}

pub fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    match sorted.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => sorted[n / 2],
        n => f64::midpoint(sorted[n / 2 - 1], sorted[n / 2]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_slows_both_builds_of_a_round_cancels_out() {
        let base = [10.0, 14.0, 10.5, 20.0];
        let twice = base.map(|value| value * 2.0);
        let pairs = Estimate::of_pairs(&base, &twice);
        assert!((pairs.mean - 2.0).abs() < 1e-9 && pairs.is_within(0.001));
        assert!(pairs.is_different());
        assert!(!Estimate::of(&base).is_within(0.1));
    }

    #[test]
    fn one_run_is_never_enough() {
        assert!(!Estimate::of_pairs(&[10.0], &[5.0]).is_within(0.5));
        assert!(!Estimate::of_pairs(&[10.0], &[5.0]).is_different());
    }

    #[test]
    fn noise_is_not_called_a_difference() {
        let noisy = Estimate::of_pairs(&[10.0, 10.0, 10.0], &[10.4, 9.7, 10.2]);
        assert!(!noisy.is_different());
        assert!(noisy.as_change().starts_with('~'));
    }

    #[test]
    fn the_median_of_an_even_count_is_between_the_two() {
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
    }
}
