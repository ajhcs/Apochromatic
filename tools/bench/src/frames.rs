//! The frames in the log of a viewer; see `startup.rs` of the app.
use std::collections::BTreeMap;

pub type Row = BTreeMap<String, f64>;
/// When a line was written, in ms, and what it says.
pub type Step = (f64, String);

pub fn steps(text: &str) -> Vec<Step> {
    text.lines()
        .filter_map(|line| {
            let (ms, what) = line.split_once(" ms  ")?;
            Some((ms.trim().parse().ok()?, what.to_owned()))
        })
        .collect()
}

/// When the first picture was shown, with the document in it if there is one.
pub fn first_picture(steps: &[Step], document: bool) -> Option<f64> {
    let drawn = match document {
        true => steps.iter().position(|(_, what)| what == "picture drawn")?,
        false => 0,
    };
    let shown = steps[drawn..]
        .iter()
        .find(|(_, what)| what == "presented")?;
    Some(shown.0)
}

/// The means of the frames painted from `from` to `to`, in ms of the log.
pub fn frames(steps: &[Step], from: f64, to: f64) -> Option<Row> {
    let (mut sums, mut totals) = (Row::new(), vec![]);
    let (mut start, mut drawn, mut last) = (None, None, None::<f64>);
    for (t, what) in steps {
        if what.starts_with("software draws") {
            (start, drawn) = (Some(*t), None);
        } else if what == "software drawn" {
            drawn = Some(*t);
        } else if what == "presented" {
            if let (Some(s), Some(d), Some(l)) = (start, drawn, last)
                && s >= from
                && s <= to
            {
                totals.push(t - l);
                for (name, value) in [
                    ("before", s - l),
                    ("draw", d - s),
                    ("present", t - d),
                    ("total", t - l),
                ] {
                    *sums.entry(name.to_owned()).or_default() += value;
                }
            }
            last = Some(*t);
            start = None;
        }
    }
    if totals.len() < 2 {
        return None;
    }
    let count = totals.len() as f64;
    sums.values_mut().for_each(|sum| *sum /= count);
    totals.sort_by(f64::total_cmp);
    let at = |share: f64| totals[((count - 1.0) * share).round() as usize];
    let late = totals.iter().filter(|total| **total > 17.5).count() as f64;
    let more = [
        ("frames", count),
        ("fps", 1000.0 / sums["total"]),
        ("total_median", at(0.5)),
        ("total_p95", at(0.95)),
        ("total_max", at(1.0)),
        ("late_percent", 100.0 * late / count),
    ];
    sums.extend(more.map(|(name, value)| (name.to_owned(), value)));
    Some(sums)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_measured_from_one_shown_to_the_next() {
        let log = "  1.0 ms  presented
noise
 11.0 ms  software draws Size
 14.0 ms  software drawn
 15.0 ms  presented
 16.0 ms  software draws Size
 20.0 ms  software drawn
 21.0 ms  presented
";
        let row = frames(&steps(log), 0.0, 100.0).unwrap();
        let of = |names: [&str; 3]| names.map(|name| row[name]);
        assert_eq!(of(["frames", "total", "fps"]), [2.0, 10.0, 100.0]);
        assert_eq!(of(["before", "draw", "present"]), [5.5, 3.5, 1.0]);
        assert_eq!(
            of(["total_max", "late_percent", "frames"]),
            [14.0, 0.0, 2.0]
        );
        assert!(frames(&steps(log), 15.0, 100.0).is_none());
    }

    #[test]
    fn the_first_picture_is_the_one_with_the_document() {
        let log = steps("1.0 ms  presented\n2.0 ms  picture drawn\n3.0 ms  presented\n");
        assert_eq!(first_picture(&log, false), Some(1.0));
        assert_eq!(first_picture(&log, true), Some(3.0));
        assert_eq!(first_picture(&log[..2], true), None);
    }
}
