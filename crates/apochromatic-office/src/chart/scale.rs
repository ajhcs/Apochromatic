//! Axis ranges and tick steps the way Excel picks them, and the arithmetic
//! on data that charts need before drawing: stacking and thinning.

/// A value axis: where it starts and ends, and where its ticks fall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub log: Option<f64>,
    pub reversed: bool,
}

/// What a file states about an axis; the rest is picked from the data.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fixed {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major: Option<f64>,
    pub log: Option<f64>,
    pub reversed: bool,
}

const MAX_TICKS: usize = 2000;

impl Scale {
    /// Where `value` falls from the start (0) to the end (1) of the axis.
    pub fn fraction(&self, value: f64) -> f32 {
        let span = match self.log {
            Some(base) => {
                let (lo, hi) = (
                    self.min.max(f64::MIN_POSITIVE),
                    self.max.max(f64::MIN_POSITIVE),
                );
                let at = (value.max(f64::MIN_POSITIVE).ln() - lo.ln()) / base.ln();
                at / ((hi.ln() - lo.ln()) / base.ln()).max(1e-12)
            }
            None => (value - self.min) / (self.max - self.min).max(1e-300),
        };
        let span = if span.is_finite() { span } else { 0.0 };
        (if self.reversed { 1.0 - span } else { span }) as f32
    }

    /// Tick values from the start of the axis, bounded in number.
    pub fn ticks(&self) -> Vec<f64> {
        match self.log {
            Some(base) => log_ticks(self.min, self.max, base),
            None => ticks(self.min, self.max, self.step),
        }
    }

    /// Where an axis that crosses at `value` falls, kept on the axis.
    pub fn clamp(&self, value: f64) -> f64 {
        value.clamp(self.min.min(self.max), self.max.max(self.min))
    }
}

/// The smallest 1, 2 or 5 times a power of ten that leaves no more than
/// `intervals` steps over `range`.
pub fn nice_step(range: f64, intervals: usize) -> f64 {
    if !(range.is_finite() && range > 0.0) {
        return 1.0;
    }
    let intervals = intervals.max(1) as f64;
    let rough = range / intervals;
    let power = 10f64.powf(rough.log10().floor());
    for factor in [1.0, 2.0, 5.0, 10.0] {
        let step = factor * power;
        if range / step <= intervals * (1.0 + 1e-9) {
            return step;
        }
    }
    10.0 * power
}

/// Builds a scale for data from `low` to `high`, with at most `intervals`
/// steps, as Excel's and PowerPoint's automatic axis does: zero is included
/// unless the data sit far from it (smallest value within 5/6 of the largest),
/// the top gets 5% of the range as headroom, the step is the smallest of
/// 1, 2 and 5 times a power of ten that keeps the labels from crowding
/// (`intervals`, worked out by the caller from the font size and the room), and
/// the ends are rounded out to that step. So data topping at 5 on a roomy
/// axis run 0 to 6 in ones, 32 runs 0 to 35 in fives, and 100 runs 0 to 120
/// in twenties. The sources are Microsoft's note on how Excel picks axis
/// scales and the axes of real PowerPoint charts; neither renderer here is
/// used as the answer.
pub fn build(low: f64, high: f64, intervals: usize, fixed: Fixed) -> Scale {
    if let Some(base) = fixed.log {
        return log_scale(low, high, base, fixed);
    }
    let (mut low, mut high) = if low.is_finite() && high.is_finite() && low <= high {
        (low, high)
    } else {
        (0.0, 1.0)
    };
    let (auto_min, auto_max) = auto_bounds(low, high);
    low = fixed.min.unwrap_or(auto_min);
    high = fixed.max.unwrap_or(auto_max);
    if let (Some(min), None) = (fixed.min, fixed.max) {
        high = high.max(min + 1e-9);
    }
    if let (None, Some(max)) = (fixed.min, fixed.max) {
        low = low.min(max - 1e-9);
    }
    if high.is_nan() || high <= low {
        high = low + 1.0;
    }
    let step = fixed
        .major
        .filter(|m| *m > 0.0 && (high - low) / m <= MAX_TICKS as f64)
        .unwrap_or_else(|| nice_step(high - low, intervals));
    // Ends that were not asked for land on a tick.
    let min = fixed
        .min
        .unwrap_or_else(|| (low / step + 1e-9).floor() * step);
    let max = fixed
        .max
        .unwrap_or_else(|| (high / step - 1e-9).ceil() * step);
    Scale {
        min,
        max: if max > min { max } else { min + step },
        step,
        log: None,
        reversed: fixed.reversed,
    }
}

/// Excel's rule: include zero if the data's smallest value is more than a
/// sixth of the way down from the largest, and add 5% above and below.
fn auto_bounds(low: f64, high: f64) -> (f64, f64) {
    if low >= 0.0 {
        let min = if high > 0.0 && low < high * 5.0 / 6.0 {
            0.0
        } else if high > low {
            low - 0.05 * (high - low)
        } else {
            0.0
        };
        let max = if high > min {
            high + 0.05 * (high - min)
        } else {
            min + 1.0
        };
        (min, max)
    } else if high <= 0.0 {
        let (min, max) = auto_bounds(-high, -low);
        (-max, -min)
    } else {
        let room = 0.05 * (high - low);
        (low - room, high + room)
    }
}

fn log_scale(low: f64, high: f64, base: f64, fixed: Fixed) -> Scale {
    let positive = |value: f64| value.is_finite() && value > 0.0;
    let (low, high) = if positive(low) && positive(high) && low <= high {
        (low, high)
    } else {
        (1.0, base)
    };
    let min = fixed
        .min
        .filter(|v| positive(*v))
        .unwrap_or_else(|| base.powf((low.ln() / base.ln() + 1e-9).floor()));
    let max = fixed
        .max
        .filter(|v| positive(*v))
        .unwrap_or_else(|| base.powf((high.ln() / base.ln() - 1e-9).ceil()));
    Scale {
        min,
        max: if max > min { max } else { min * base },
        step: base,
        log: Some(base),
        reversed: fixed.reversed,
    }
}

/// `min`, `min + step` and on, up to `max`, without float drift.
pub fn ticks(min: f64, max: f64, step: f64) -> Vec<f64> {
    if !(step > 0.0 && step.is_finite() && max >= min) {
        return Vec::new();
    }
    let count = (((max - min) / step) + 1e-6).floor() as usize;
    let count = count.min(MAX_TICKS);
    let digits = (-step.log10().floor()).clamp(0.0, 12.0) as i32 + 2;
    let scale = 10f64.powi(digits);
    (0..=count)
        .map(|i| {
            let value = min + step * i as f64;
            (value * scale).round() / scale
        })
        .collect()
}

pub fn log_ticks(min: f64, max: f64, base: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut value = min;
    while value <= max * (1.0 + 1e-9) && out.len() < 64 {
        out.push(value);
        value *= base;
    }
    out
}

/// Stacks `series` per category: each entry is where a value starts and ends.
/// Positive and negative values pile up on their own sides of zero, as bars
/// do; `cumulative` instead adds signed values, as lines and areas do.
/// `percent` scales each category to a total of 1. Missing values count as 0.
pub fn stack(series: &[&[f64]], cumulative: bool, percent: bool) -> Vec<Vec<(f64, f64)>> {
    let length = series.iter().map(|s| s.len()).max().unwrap_or(0);
    let mut out: Vec<Vec<(f64, f64)>> = series.iter().map(|_| vec![(0.0, 0.0); length]).collect();
    for at in 0..length {
        let value = |s: &&[f64]| s.get(at).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
        let total: f64 = series.iter().map(|s| value(s).abs()).sum();
        let divisor = if percent && total > 0.0 { total } else { 1.0 };
        let (mut up, mut down) = (0.0, 0.0);
        for (row, s) in out.iter_mut().zip(series) {
            let v = value(s) / divisor;
            let pile = if cumulative || v >= 0.0 {
                &mut up
            } else {
                &mut down
            };
            let from = *pile;
            *pile += v;
            row[at] = (from, *pile);
        }
    }
    out
}

/// Shrinks `values` by taking groups of `group`, keeping in each the
/// one furthest from zero, so spikes survive.
pub fn resample_by(values: &[f64], group: usize) -> Vec<f64> {
    values
        .chunks(group.max(1))
        .map(|chunk| {
            chunk
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .fold(f64::NAN, |best, v| {
                    if best.is_nan() || v.abs() > best.abs() {
                        v
                    } else {
                        best
                    }
                })
        })
        .collect()
}

/// Thins a line already placed on the page: points that fall in the same
/// `width` wide column are replaced by the first, lowest, highest and last
/// of them, in order, so the drawn shape stays the same.
pub fn decimate(points: &[(f32, f32)], width: f32) -> Vec<(f32, f32)> {
    if points.len() < 4 || width.is_nan() || width <= 0.0 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len().min(4096));
    let mut start = 0;
    while start < points.len() {
        let column = (points[start].0 / width).floor();
        let mut end = start + 1;
        while end < points.len() && (points[end].0 / width).floor() == column {
            end += 1;
        }
        extremes(&points[start..end], &mut out);
        start = end;
    }
    out
}

fn extremes(run: &[(f32, f32)], out: &mut Vec<(f32, f32)>) {
    if run.len() <= 4 {
        out.extend_from_slice(run);
        return;
    }
    let first = 0;
    let last = run.len() - 1;
    let (mut low, mut high) = (0, 0);
    for (at, point) in run.iter().enumerate() {
        if point.1 < run[low].1 {
            low = at;
        }
        if point.1 > run[high].1 {
            high = at;
        }
    }
    let mut keep = [first, low, high, last];
    keep.sort_unstable();
    let mut previous = usize::MAX;
    for at in keep {
        if at != previous {
            out.push(run[at]);
        }
        previous = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(low: f64, high: f64, intervals: usize) -> Scale {
        build(low, high, intervals, Fixed::default())
    }

    #[test]
    fn automatic_axes_follow_the_office_rule() {
        // (low, high, labels that fit) -> (min, max, step)
        let cases = [
            (0.0, 5.0, 6, (0.0, 6.0, 1.0)),
            (1.0, 5.0, 8, (0.0, 6.0, 1.0)),
            (2.0, 32.0, 8, (0.0, 35.0, 5.0)),
            (2.0, 32.0, 4, (0.0, 40.0, 10.0)),
            (0.0, 100.0, 10, (0.0, 120.0, 20.0)),
            (0.0, 100.0, 5, (0.0, 150.0, 50.0)),
            (1.0, 4.5, 6, (0.0, 5.0, 1.0)),
            (-4.0, 6.0, 8, (-6.0, 8.0, 2.0)),
            (0.0, 0.9, 10, (0.0, 1.0, 0.1)),
            (950.0, 1000.0, 8, (940.0, 1010.0, 10.0)),
        ];
        for (low, high, fit, (min, max, step)) in cases {
            let s = build(low, high, fit, Fixed::default());
            assert!(
                (s.min - min).abs() < 1e-9
                    && (s.max - max).abs() < 1e-9
                    && (s.step - step).abs() < 1e-9,
                "{low}..{high} in {fit}: got {} {} {}",
                s.min,
                s.max,
                s.step
            );
        }
    }

    #[test]
    fn steps_are_one_two_or_five() {
        assert_eq!(nice_step(100.0, 6), 20.0);
        assert_eq!(nice_step(4.5, 6), 1.0);
        assert_eq!(nice_step(0.7, 6), 0.2);
        assert_eq!(nice_step(1500.0, 10), 200.0);
        assert_eq!(nice_step(0.0, 5), 1.0);
        assert_eq!(nice_step(f64::NAN, 5), 1.0);
    }

    #[test]
    fn auto_axis_starts_at_zero_and_leaves_room() {
        let s = auto(2.5, 4.5, 6);
        assert_eq!((s.min, s.max, s.step), (0.0, 5.0, 1.0));
        let s = auto(0.0, 100.0, 6);
        assert_eq!((s.min, s.max, s.step), (0.0, 120.0, 20.0));
    }

    #[test]
    fn data_far_from_zero_keep_a_cut_axis() {
        let s = auto(95.0, 100.0, 6);
        assert!(s.min > 80.0, "min was {}", s.min);
        assert!(s.max >= 100.0);
    }

    #[test]
    fn negative_data_mirror() {
        let s = auto(-4.0, -1.0, 6);
        assert_eq!(s.max, 0.0);
        assert!(s.min <= -4.0);
        let s = auto(-3.0, 8.0, 6);
        assert!(s.min <= -3.0 && s.max >= 8.0);
        assert_eq!(s.min % s.step, 0.0);
    }

    #[test]
    fn stated_values_win() {
        let fixed = Fixed {
            min: Some(10.0),
            max: Some(50.0),
            major: Some(10.0),
            ..Fixed::default()
        };
        let s = build(0.0, 1000.0, 6, fixed);
        assert_eq!((s.min, s.max, s.step), (10.0, 50.0, 10.0));
        assert_eq!(s.ticks(), [10.0, 20.0, 30.0, 40.0, 50.0]);
        let bad = Fixed {
            min: Some(5.0),
            max: Some(1.0),
            ..Fixed::default()
        };
        let s = build(0.0, 1.0, 5, bad);
        assert!(s.max > s.min);
    }

    #[test]
    fn ticks_do_not_drift() {
        let s = auto(0.0, 1.0, 10);
        let t = s.ticks();
        assert_eq!(t[3], 0.6);
        assert!(t.len() <= 12);
        assert_eq!(ticks(0.0, 1.0, 0.0), Vec::<f64>::new());
        assert!(ticks(0.0, 1e12, 1.0).len() <= MAX_TICKS + 1);
    }

    #[test]
    fn log_axes_use_decades() {
        let s = build(
            3.0,
            4500.0,
            6,
            Fixed {
                log: Some(10.0),
                ..Fixed::default()
            },
        );
        assert_eq!((s.min, s.max), (1.0, 10000.0));
        assert_eq!(s.ticks(), [1.0, 10.0, 100.0, 1000.0, 10000.0]);
        assert!((s.fraction(100.0) - 0.5).abs() < 1e-6);
        let s = build(
            -1.0,
            0.0,
            6,
            Fixed {
                log: Some(10.0),
                ..Fixed::default()
            },
        );
        assert!(s.min > 0.0);
    }

    #[test]
    fn fraction_follows_reversal() {
        let mut s = auto(0.0, 10.0, 5);
        let at = s.fraction(s.max / 4.0);
        s.reversed = true;
        assert!((s.fraction(s.max / 4.0) - (1.0 - at)).abs() < 1e-6);
    }

    #[test]
    fn stacking_keeps_signs_apart() {
        let a: &[f64] = &[1.0, -2.0, f64::NAN];
        let b: &[f64] = &[2.0, 3.0, 4.0];
        let c: &[f64] = &[-1.0, -1.0, 1.0];
        let stacked = stack(&[a, b, c], false, false);
        assert_eq!(stacked[0][0], (0.0, 1.0));
        assert_eq!(stacked[1][0], (1.0, 3.0));
        assert_eq!(stacked[2][0], (0.0, -1.0));
        assert_eq!(stacked[0][1], (0.0, -2.0));
        assert_eq!(stacked[2][1], (-2.0, -3.0));
        assert_eq!(stacked[0][2], (0.0, 0.0));
        let cumulative = stack(&[a, b], true, false);
        assert_eq!(cumulative[1][1], (-2.0, 1.0));
    }

    #[test]
    fn percent_stacks_total_one() {
        let a: &[f64] = &[1.0, 0.0];
        let b: &[f64] = &[3.0, 0.0];
        let stacked = stack(&[a, b], false, true);
        assert_eq!(stacked[0][0], (0.0, 0.25));
        assert_eq!(stacked[1][0], (0.25, 1.0));
        assert_eq!(stacked[1][1], (0.0, 0.0));
    }

    #[test]
    fn resampling_keeps_spikes() {
        let mut values = vec![1.0; 1000];
        values[503] = 90.0;
        values[10] = -50.0;
        let shrunk = resample_by(&values, 10);
        assert_eq!(shrunk.len(), 100);
        assert!(shrunk.contains(&90.0) && shrunk.contains(&-50.0));
    }

    #[test]
    fn decimation_keeps_extremes_and_order() {
        let points: Vec<(f32, f32)> = (0..10_000)
            .map(|i| {
                (
                    i as f32 * 0.01,
                    if i == 5000 { 99.0 } else { (i % 7) as f32 },
                )
            })
            .collect();
        let thin = decimate(&points, 0.5);
        assert!(thin.len() < points.len() / 5);
        assert!(thin.iter().any(|p| p.1 == 99.0));
        assert!(thin.windows(2).all(|w| w[0].0 <= w[1].0));
        let few = [(0.0, 1.0), (1.0, 2.0)];
        assert_eq!(decimate(&few, 0.5), few);
    }
}
