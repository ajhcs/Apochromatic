//! Fills that stand side by side, as those of table cells do.
//!
//! Drawn one by one, two fills that share an edge between two pixels each
//! cover part of the pixels there, and the page shows through as a thin
//! light line. So neighbours of one color become one fill, and any other
//! reaches a little way under the neighbours painted after it, which cover
//! that part again. Nothing looks different but the line, which is gone.

use std::collections::BTreeMap;

use crate::types::{Color, Paint, Path, Point, Rect, Segment};

/// Edges no further apart than this are the same edge, in points.
const SAME: f32 = 0.05;
/// How far a fill reaches under the next, in points: a pixel of a thumbnail.
const REACH: f32 = 6.0;
/// Anything no thicker is a line, as of a border. Lines are seldom wide enough
/// to cover a whole pixel, so what reached under one would darken it.
const LINE: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    pub rect: Rect,
    /// Its color, when it is all of one.
    pub plain: Option<Color>,
    /// Whether it covers all that is under it.
    pub opaque: bool,
    /// Fills of one batch have nothing else painted between them.
    pub batch: usize,
}

impl Fill {
    pub fn new(rect: Rect, paint: &Paint, batch: usize) -> Self {
        let solid = |color: &Color| color.alpha >= 0.999;
        Self {
            rect,
            plain: match paint {
                Paint::Solid(color) => Some(*color),
                _ => None,
            },
            opaque: match paint {
                Paint::Solid(color) => solid(color),
                Paint::Gradient(gradient) => gradient.stops.iter().all(|(_, color)| solid(color)),
                Paint::Pattern(hatch) => solid(&hatch.back),
            },
            batch,
        }
    }

    fn is_line(&self) -> bool {
        self.rect.width.min(self.rect.height) <= LINE
    }
}

fn right(rect: &Rect) -> f32 {
    rect.x + rect.width
}

fn bottom(rect: &Rect) -> f32 {
    rect.y + rect.height
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= SAME
}

/// What to paint for `fills`, given in the order they are painted: outlines
/// and the fill each has the paint of. No two outlines overlap themselves.
pub fn seamless(fills: &[Fill]) -> Vec<(usize, Path)> {
    let joined = join(fills);
    let edges = Edges::new(&joined);
    joined
        .iter()
        .enumerate()
        .map(|(order, (index, fill))| (*index, edges.outline(order, fill)))
        .collect()
}

/// Joins neighbours of one color: those side by side in a row, and rows that
/// can be seen through, which cannot reach under each other.
fn join(fills: &[Fill]) -> Vec<(usize, Fill)> {
    let mut rows: Vec<(usize, Fill)> = Vec::with_capacity(fills.len());
    for (index, fill) in fills.iter().enumerate() {
        if let Some((_, last)) = rows.last_mut()
            && last.batch == fill.batch
            && last.plain.is_some()
            && last.plain == fill.plain
            && same(last.rect.y, fill.rect.y)
            && same(last.rect.height, fill.rect.height)
        {
            let (one, other) = (last.rect, fill.rect);
            if same(right(&one), other.x) {
                last.rect.width = right(&other) - one.x;
                continue;
            }
            // Columns that run from the right.
            if same(right(&other), one.x) {
                last.rect.x = other.x;
                last.rect.width = right(&one) - other.x;
                continue;
            }
        }
        rows.push((index, *fill));
    }
    let mut out: Vec<(usize, Fill)> = Vec::with_capacity(rows.len());
    // Where those are that end at a height, by the height.
    let mut ends: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (index, fill) in rows {
        if fill.opaque || fill.plain.is_none() {
            out.push((index, fill));
            continue;
        }
        let above = near(&ends, fill.rect.y).find(|at| {
            let above = &out[*at].1;
            above.batch == fill.batch
                && above.plain == fill.plain
                && same(bottom(&above.rect), fill.rect.y)
                && same(above.rect.x, fill.rect.x)
                && same(above.rect.width, fill.rect.width)
        });
        let at = above.unwrap_or(out.len());
        if above.is_some() {
            let rect = &mut out[at].1.rect;
            rect.height = bottom(&fill.rect) - rect.y;
        } else {
            out.push((index, fill));
        }
        ends.entry(key(bottom(&fill.rect))).or_default().push(at);
    }
    out
}

fn key(at: f32) -> i64 {
    (at / SAME).round() as i64
}

/// What is listed at `at` or as near as the same edge may be.
fn near(edges: &BTreeMap<i64, Vec<usize>>, at: f32) -> impl Iterator<Item = usize> + '_ {
    let at = key(at);
    edges
        .range(at.saturating_sub(2)..=at.saturating_add(2))
        .flat_map(|(_, found)| found.iter().rev().copied())
}

/// The opaque fills, but not lines, by where they start and end, across and down.
struct Edges<'a> {
    fills: &'a [(usize, Fill)],
    /// Left, top, right and bottom.
    sides: [BTreeMap<i64, Vec<usize>>; 4],
}

impl<'a> Edges<'a> {
    fn new(fills: &'a [(usize, Fill)]) -> Self {
        let mut sides: [BTreeMap<i64, Vec<usize>>; 4] = Default::default();
        if fills.len() > 1 {
            for (order, (_, fill)) in fills.iter().enumerate() {
                if !fill.opaque || fill.is_line() {
                    continue;
                }
                let rect = &fill.rect;
                let edges = [rect.x, rect.y, right(rect), bottom(rect)];
                for (side, edge) in sides.iter_mut().zip(edges) {
                    side.entry(key(edge)).or_default().push(order);
                }
            }
            for (side, edges) in sides.iter_mut().enumerate() {
                for found in edges.values_mut() {
                    found.sort_by(|a, b| {
                        let start = |order: &usize| along(&fills[*order].1.rect, side).0;
                        start(a).total_cmp(&start(b))
                    });
                }
            }
        }
        Self { fills, sides }
    }

    /// The fill, with what of it reaches under those painted after it.
    fn outline(&self, order: usize, fill: &Fill) -> Path {
        let mut path = Path::rect(fill.rect);
        if fill.is_line() {
            return path;
        }
        let rect = &fill.rect;
        // The side of the neighbours that meets each edge, and which way out
        // of the fill is.
        let edges = [
            (0, right(rect), 1.0),
            (1, bottom(rect), 1.0),
            (2, rect.x, -1.0),
            (3, rect.y, -1.0),
        ];
        for (side, edge, out) in edges {
            self.reach(order, rect, side, edge, out, &mut path);
        }
        path
    }

    /// Whether a fill painted after this one has its `side` at `edge` there.
    fn later(&self, order: usize, side: usize, edge: f32, there: f32) -> bool {
        let at = key(edge);
        let mut found = self.sides[side].range(at.saturating_sub(2)..=at.saturating_add(2));
        found.any(|(_, found)| {
            let started =
                found.partition_point(|other| along(&self.fills[*other].1.rect, side).0 <= there);
            // They seldom lie over each other, so it is one of the last.
            found[..started].iter().rev().take(8).any(|other| {
                let rect = &self.fills[*other].1.rect;
                let own = [rect.x, rect.y, right(rect), bottom(rect)][side];
                *other > order && same(own, edge) && there <= along(rect, side).1
            })
        })
    }

    fn reach(&self, order: usize, rect: &Rect, side: usize, edge: f32, out: f32, to: &mut Path) {
        let (start, end) = along(rect, side);
        let mut spans: Vec<(f32, f32, f32)> = Vec::new();
        let at = key(edge);
        for (_, found) in self.sides[side].range(at.saturating_sub(2)..=at.saturating_add(2)) {
            let first = found
                .partition_point(|other| along(&self.fills[*other].1.rect, side).1 < start - SAME);
            for other in &found[first..] {
                let next = &self.fills[*other].1.rect;
                let (from, until) = along(next, side);
                if from > end + SAME {
                    break;
                }
                let own = [next.x, next.y, right(next), bottom(next)][side];
                if *other > order && same(own, edge) && until > start - SAME {
                    let deep = if side.is_multiple_of(2) {
                        next.width
                    } else {
                        next.height
                    };
                    spans.push((from, until, deep));
                }
            }
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut spans = spans.into_iter().peekable();
        while let Some((from, mut until, deep)) = spans.next() {
            let mut deep = REACH.min(deep / 2.0);
            while let Some(next) = spans.next_if(|next| next.0 <= until + SAME) {
                until = until.max(next.1);
                deep = deep.min(next.2 / 2.0);
            }
            // Only what is beside the fill, and a corner when the fill next
            // to it there comes later as well. An earlier one would have
            // this fill show in its own edge.
            if until.min(end) - from.max(start) <= SAME || deep <= 0.0 {
                continue;
            }
            let corner = |beside: usize, at: f32| {
                let own = edge - out * SAME * 4.0;
                let later = self.later(order, beside, at, own);
                if later { deep } else { 0.0 }
            };
            let low = from.max(start - corner(3 - side % 2, start));
            let high = until.min(end + corner(1 - side % 2, end));
            // Where the neighbours end the reach narrows, so that it does not
            // darken their outer edge.
            let narrow = |own: f32, cut: f32| if same(own, cut) { deep } else { 0.0 };
            let middle = (low + high) / 2.0;
            let (deep_low, deep_high) = (
                (low + narrow(from, low)).min(middle),
                (high - narrow(until, high)).max(middle),
            );
            let far = edge + out * deep;
            let mut corners = [(low, edge), (high, edge), (deep_high, far), (deep_low, far)];
            // All parts go round the same way, or they would cut each other.
            if side.is_multiple_of(2) == (out > 0.0) {
                corners.reverse();
            }
            let corners = corners.map(|(along, across)| match side % 2 {
                0 => Point {
                    x: across,
                    y: along,
                },
                _ => Point {
                    x: along,
                    y: across,
                },
            });
            to.0.push(Segment::Move(corners[0]));
            to.0.extend(corners[1..].iter().map(|at| Segment::Line(*at)));
            to.0.push(Segment::Close);
        }
    }
}

/// From where to where a rectangle goes along one of its sides.
fn along(rect: &Rect, side: usize) -> (f32, f32) {
    if side.is_multiple_of(2) {
        (rect.y, bottom(rect))
    } else {
        (rect.x, right(rect))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Color = Color::rgb(0.1, 0.1, 0.3);
    const LIGHT: Color = Color::rgb(0.9, 0.9, 0.9);

    fn fill(x: f32, y: f32, width: f32, height: f32, color: Color) -> Fill {
        let rect = Rect {
            x,
            y,
            width,
            height,
        };
        Fill::new(rect, &Paint::Solid(color), 0)
    }

    /// The outlines as their corners, each going round the same way.
    fn parts(path: &Path) -> Vec<Vec<Point>> {
        let mut parts: Vec<Vec<Point>> = Vec::new();
        for segment in &path.0 {
            match segment {
                Segment::Move(at) => parts.push(vec![*at]),
                Segment::Line(at) => parts.last_mut().unwrap().push(*at),
                _ => {}
            }
        }
        for part in &parts {
            let turn: f32 = (0..part.len())
                .map(|at| {
                    let (a, b) = (part[at], part[(at + 1) % part.len()]);
                    a.x * b.y - b.x * a.y
                })
                .sum();
            assert!(turn > 0.0, "{part:?}");
        }
        parts
    }

    fn inside(path: &Path, x: f32, y: f32) -> bool {
        parts(path).iter().any(|part| {
            (0..part.len()).all(|at| {
                let (a, b) = (part[at], part[(at + 1) % part.len()]);
                (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x) >= 0.0
            })
        })
    }

    #[test]
    fn a_row_of_one_color_is_one_fill() {
        let row = [
            fill(0.0, 0.0, 33.3, 20.0, DARK),
            fill(33.3, 0.0, 41.7, 20.0, DARK),
            fill(75.0, 0.0, 25.0, 20.0, DARK),
        ];
        let made = seamless(&row);
        assert_eq!(made.len(), 1);
        assert!(inside(&made[0].1, 99.9, 19.9) && !inside(&made[0].1, 100.1, 10.0));
        let backwards: Vec<Fill> = row.iter().rev().copied().collect();
        assert_eq!(seamless(&backwards).len(), 1);
        // Something may lie between them that the second covers.
        let mut apart = row;
        apart[1].batch = 1;
        assert_eq!(seamless(&apart).len(), 3);
    }

    #[test]
    fn a_fill_reaches_under_the_next_and_not_out_of_the_table() {
        // Two by two, the last cell without a fill.
        let cells = [
            fill(0.0, 0.0, 50.0, 20.0, DARK),
            fill(50.0, 0.0, 50.0, 20.0, LIGHT),
            fill(0.0, 20.0, 50.0, 20.0, LIGHT),
        ];
        let made = seamless(&cells);
        assert_eq!(made.len(), 3);
        let first = &made[0].1;
        assert!(inside(first, 51.0, 10.0) && inside(first, 25.0, 21.0));
        assert!(!inside(first, 51.0, 22.0), "nothing is painted there after");
        for (_, path) in &made {
            for (x, y) in [
                (-0.1, 10.0),
                (25.0, -0.1),
                (100.1, 10.0),
                (25.0, 40.1),
                (75.0, 20.1),
            ] {
                assert!(!inside(path, x, y), "{x} {y}");
            }
        }
        // The later ones have nothing to reach under.
        assert_eq!(parts(&made[2].1).len(), 1);
    }

    #[test]
    fn a_fill_goes_under_the_corner_where_four_meet() {
        let cells = [
            fill(0.0, 0.0, 50.0, 20.0, DARK),
            fill(50.0, 0.0, 50.0, 20.0, LIGHT),
            fill(0.0, 20.0, 50.0, 20.0, LIGHT),
            fill(50.0, 20.0, 50.0, 20.0, DARK),
        ];
        assert!(inside(&seamless(&cells)[0].1, 50.5, 20.5));
    }

    #[test]
    fn what_can_be_seen_through_is_joined_and_never_reached_under() {
        let faint = Color { alpha: 0.5, ..DARK };
        let made = seamless(&[
            fill(0.0, 0.0, 50.0, 20.0, faint),
            fill(50.0, 0.0, 50.0, 20.0, faint),
            fill(0.0, 20.0, 50.0, 20.0, faint),
            fill(50.0, 20.0, 50.0, 20.0, faint),
        ]);
        assert_eq!(made.len(), 1);
        assert!(inside(&made[0].1, 99.0, 39.0));
        let made = seamless(&[
            fill(0.0, 0.0, 50.0, 20.0, DARK),
            fill(50.0, 0.0, 50.0, 20.0, faint),
        ]);
        assert!(!inside(&made[0].1, 50.5, 10.0));
    }

    #[test]
    fn a_corner_is_left_alone_when_what_is_beside_it_came_before() {
        let cells = [
            fill(0.0, 0.0, 50.0, 20.0, LIGHT),
            fill(50.0, 0.0, 50.0, 20.0, DARK),
            fill(0.0, 20.0, 50.0, 20.0, LIGHT),
            fill(50.0, 20.0, 50.0, 20.0, LIGHT),
        ];
        // The second would show between the first and the third.
        let second = &seamless(&cells)[1].1;
        assert!(inside(second, 51.0, 20.5) && !inside(second, 49.0, 20.5));
    }

    #[test]
    fn lines_stay_as_they_are() {
        let made = seamless(&[
            fill(0.0, 0.0, 50.0, 0.5, DARK),
            fill(50.0, 0.0, 0.5, 20.0, LIGHT),
            fill(50.5, 0.0, 50.0, 20.0, DARK),
        ]);
        assert!(made.iter().all(|(_, path)| parts(path).len() == 1));
    }

    #[test]
    fn a_long_table_takes_no_longer_for_its_length() {
        let cell = |at: usize| {
            let (row, column) = (at / 100, at % 100);
            let color = if at.is_multiple_of(2) { DARK } else { LIGHT };
            fill(column as f32 * 9.1, row as f32 * 7.3, 9.1, 7.3, color)
        };
        let cells: Vec<Fill> = (0..50_000).map(cell).collect();
        let start = std::time::Instant::now();
        assert_eq!(seamless(&cells).len(), 50_000);
        assert!(start.elapsed().as_secs() < 5);
    }
}
