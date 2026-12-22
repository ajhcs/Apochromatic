//! Breaking a paragraph into lines, over the widths of its clusters alone, so
//! nothing here needs a font.

use std::ops::Range;

use super::style::TabKind;

/// One cluster of a paragraph: what can be neither split nor reshaped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Unit {
    pub width: f32,
    /// A space that may hang past the end of a line.
    pub hang: bool,
    pub tab: bool,
    /// The line may end after it.
    pub allow_break: bool,
}

/// Tab stops from the left of the text area.
#[derive(Debug, Clone)]
pub struct Tabs {
    stops: Vec<(f32, TabKind)>,
    default: f32,
}

impl Tabs {
    pub fn new(stops: &[(f32, TabKind)], default: f32) -> Self {
        let mut stops = stops.to_vec();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            stops,
            default: if default.is_finite() && default > 1.0 {
                default
            } else {
                72.0
            },
        }
    }

    /// The stop after `x`: a listed one, then multiples of the default.
    pub fn next(&self, x: f32) -> (f32, TabKind) {
        if !x.is_finite() {
            return (x, TabKind::Left);
        }
        if let Some(stop) = self.stops.iter().find(|stop| stop.0 > x + 0.01) {
            return *stop;
        }
        (
            ((x / self.default).floor() + 1.0) * self.default,
            TabKind::Left,
        )
    }
}

/// Where lines may run: from `start` to `end`, from the left of the area.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub start: f32,
    pub end: f32,
}

/// Greedy lines, ending at the last break opportunity that fits. Spaces
/// hang past the end; a word wider than the line breaks between clusters.
pub fn break_units(units: &[Unit], first: Span, rest: Span, tabs: &Tabs) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < units.len() {
        let span = if lines.is_empty() { first } else { rest };
        let wrapped = !lines.is_empty();
        let end = fit(units, start, span, tabs, wrapped).max(start + 1);
        lines.push(start..end);
        start = end;
    }
    lines
}

/// Whether the tab at `index` opens a line that wrapped: it takes no room,
/// so a space-then-tab at a wrap does not indent the line.
fn dropped(units: &[Unit], start: usize, index: usize, wrapped: bool) -> bool {
    wrapped && units[start..index].iter().all(|unit| unit.tab)
}

/// Where the line from unit `start` ends.
pub fn fit(units: &[Unit], start: usize, span: Span, tabs: &Tabs, wrapped: bool) -> usize {
    let mut x = span.start;
    let mut candidate = None;
    for (index, unit) in units.iter().enumerate().skip(start) {
        let width = if unit.tab && dropped(units, start, index, wrapped) {
            0.0
        } else if unit.tab {
            (tabs.next(x).0 - x).max(0.0)
        } else {
            unit.width
        };
        if !unit.hang && !unit.tab && x + width > span.end + 0.001 && index > start {
            return candidate.unwrap_or(index);
        }
        x += width;
        if unit.allow_break {
            candidate = Some(index + 1);
        }
    }
    units.len()
}

/// The width of each unit of a line, tabs included. Centered and right tabs
/// take what follows them up to the next tab into account.
pub fn widths(units: &[Unit], x0: f32, tabs: &Tabs, wrapped: bool) -> Vec<f32> {
    let mut widths = Vec::with_capacity(units.len());
    let mut x = x0;
    for (index, unit) in units.iter().enumerate() {
        let width = if unit.tab && dropped(units, 0, index, wrapped) {
            0.0
        } else if unit.tab {
            let (stop, kind) = tabs.next(x);
            let follow: f32 = units[index + 1..]
                .iter()
                .take_while(|unit| !unit.tab)
                .filter(|unit| !unit.hang)
                .map(|unit| unit.width)
                .sum();
            let target = match kind {
                TabKind::Left => stop,
                TabKind::Center => stop - follow / 2.0,
                TabKind::Right => stop - follow,
            };
            (target - x).max(0.0)
        } else {
            unit.width
        };
        x += width;
        widths.push(width);
    }
    widths
}

/// How many trailing units hang, and their width.
pub fn hanging(units: &[Unit], widths: &[f32]) -> (usize, f32) {
    let count = units.iter().rev().take_while(|unit| unit.hang).count();
    let width = widths[widths.len() - count..].iter().sum();
    (count, width)
}

/// Positions in visual order of items with these bidi levels: the standard
/// rule of reversing runs at each level from the highest down to the lowest
/// odd one.
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(&highest) = levels.iter().max() else {
        return order;
    };
    let Some(lowest_odd) = levels.iter().copied().filter(|l| l % 2 == 1).min() else {
        return order;
    };
    for level in (lowest_odd..=highest).rev() {
        let mut index = 0;
        while index < order.len() {
            if levels[order[index]] < level {
                index += 1;
                continue;
            }
            let end = order[index..]
                .iter()
                .position(|&item| levels[item] < level)
                .map_or(order.len(), |length| index + length);
            order[index..end].reverse();
            index = end;
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Units from a string: every letter 10 wide, spaces 5 and hanging.
    fn units(text: &str) -> Vec<Unit> {
        text.chars()
            .map(|c| Unit {
                width: if c == ' ' { 5.0 } else { 10.0 },
                hang: c == ' ',
                tab: c == '\t',
                allow_break: c == ' ' || c == '-',
            })
            .collect()
    }

    fn lines(text: &str, width: f32) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        let tabs = Tabs::new(&[], 72.0);
        let span = Span {
            start: 0.0,
            end: width,
        };
        break_units(&units(text), span, span, &tabs)
            .into_iter()
            .map(|range| chars[range].iter().collect())
            .collect()
    }

    #[test]
    fn breaks_after_the_last_word_that_fits_and_spaces_hang() {
        assert_eq!(lines("aaa bbb ccc", 70.0), ["aaa bbb ", "ccc"]);
        // "aaa bbb" is 65 wide; its space hangs past 66 without breaking.
        assert_eq!(lines("aaa bbb ccc", 66.0), ["aaa bbb ", "ccc"]);
        assert_eq!(lines("aaa bbb ccc", 64.0), ["aaa ", "bbb ", "ccc"]);
    }

    #[test]
    fn a_word_wider_than_the_line_breaks_between_clusters() {
        assert_eq!(lines("abcdefg", 30.0), ["abc", "def", "g"]);
        assert_eq!(lines("a bcdefg", 30.0), ["a ", "bcd", "efg"]);
    }

    #[test]
    fn something_always_fits() {
        assert_eq!(lines("ab", 0.0), ["a", "b"]);
        assert_eq!(lines("", 10.0), Vec::<String>::new());
    }

    #[test]
    fn the_first_line_may_start_elsewhere() {
        let tabs = Tabs::new(&[], 72.0);
        let first = Span {
            start: 40.0,
            end: 100.0,
        };
        let rest = Span {
            start: 0.0,
            end: 100.0,
        };
        let text: Vec<char> = "aaa bbb ccc".chars().collect();
        let lines = break_units(&units("aaa bbb ccc"), first, rest, &tabs);
        let split: Vec<String> = lines
            .into_iter()
            .map(|r| text[r].iter().collect())
            .collect();
        assert_eq!(split, ["aaa ", "bbb ccc"]);
    }

    #[test]
    fn tabs_use_listed_stops_then_the_default() {
        let tabs = Tabs::new(&[(50.0, TabKind::Left), (120.0, TabKind::Right)], 36.0);
        assert_eq!(tabs.next(0.0).0, 50.0);
        assert_eq!(tabs.next(50.0), (120.0, TabKind::Right));
        assert_eq!(tabs.next(120.0).0, 144.0);
        assert!(tabs.next(f32::NAN).0.is_nan());
    }

    #[test]
    fn right_and_centered_tabs_make_room_for_what_follows() {
        let units = units("a\tbcd");
        let right = Tabs::new(&[(100.0, TabKind::Right)], 72.0);
        // "a" 10, then the tab ends so that "bcd" (30) ends at 100.
        assert_eq!(
            widths(&units, 0.0, &right, false),
            [10.0, 60.0, 10.0, 10.0, 10.0]
        );
        let centered = Tabs::new(&[(100.0, TabKind::Center)], 72.0);
        assert_eq!(widths(&units, 0.0, &centered, false)[1], 75.0);
    }

    #[test]
    fn a_tab_opening_a_wrapped_line_takes_no_room() {
        let tabs = Tabs::new(&[], 72.0);
        let units = units("\tab");
        assert_eq!(widths(&units, 0.0, &tabs, true)[0], 0.0);
        assert_eq!(widths(&units, 0.0, &tabs, false)[0], 72.0);
    }

    #[test]
    fn hanging_spaces_are_counted_at_the_end_only() {
        let units = units("a b  ");
        let widths = widths(&units, 0.0, &Tabs::new(&[], 72.0), false);
        assert_eq!(hanging(&units, &widths), (2, 10.0));
    }

    #[test]
    fn visual_order_reverses_right_to_left_runs() {
        assert_eq!(visual_order(&[0, 0, 0]), [0, 1, 2]);
        assert_eq!(visual_order(&[0, 1, 1, 0]), [0, 2, 1, 3]);
        assert_eq!(visual_order(&[1, 1, 1]), [2, 1, 0]);
        // A number inside right to left text keeps its own direction.
        assert_eq!(visual_order(&[1, 2, 1]), [2, 1, 0]);
        assert_eq!(visual_order(&[]), Vec::<usize>::new());
    }
}
