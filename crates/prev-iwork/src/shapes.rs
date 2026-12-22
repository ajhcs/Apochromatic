//! Outlines both generations of files name by a few numbers.

use crate::model::{Point as At, Segment};

const ROUND: f32 = 0.552_284_8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    LeftArrow,
    RightArrow,
    DoubleArrow,
    Star,
    Plus,
}

pub fn map(path: &mut [Segment], change: impl Fn(At) -> At) {
    for segment in path {
        match segment {
            Segment::Move(p) | Segment::Line(p) => *p = change(*p),
            Segment::Curve(a, b, c) => {
                for p in [a, b, c] {
                    *p = change(*p);
                }
            }
            Segment::Close => {}
        }
    }
}

/// `path`, drawn for an area this large, at `width` by `height`.
pub fn scale(
    mut path: Vec<Segment>,
    (from_x, from_y): (f32, f32),
    width: f32,
    height: f32,
) -> Vec<Segment> {
    let by = |from: f32, to: f32| if from > 0.01 { to / from } else { 1.0 };
    let (x, y) = (by(from_x, width), by(from_y, height));
    if x != 1.0 || y != 1.0 {
        map(&mut path, |p| At {
            x: p.x * x,
            y: p.y * y,
        });
    }
    path
}

/// `path` scaled so what it covers from its corner is `width` by `height`.
/// The size files give beside a path is not always that of the path.
pub fn fit(path: Vec<Segment>, width: f32, height: f32) -> Vec<Segment> {
    let (mut right, mut bottom) = (0.0f32, 0.0f32);
    for segment in &path {
        if let Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p) = segment {
            right = right.max(p.x);
            bottom = bottom.max(p.y);
        }
    }
    let near = |a: f32, b: f32| (a - b).abs() < b.abs().max(1.0) * 0.02;
    let size = (
        if near(right, width) { width } else { right },
        if near(bottom, height) { height } else { bottom },
    );
    scale(path, size, width, height)
}

fn closed(points: &[(f32, f32)]) -> Vec<Segment> {
    let mut out: Vec<Segment> = points
        .iter()
        .enumerate()
        .map(|(index, &(x, y))| {
            let at = At { x, y };
            if index == 0 {
                Segment::Move(at)
            } else {
                Segment::Line(at)
            }
        })
        .collect();
    out.push(Segment::Close);
    out
}

pub fn rectangle(width: f32, height: f32) -> Vec<Segment> {
    closed(&[(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)])
}

pub fn rounded(radius: f32, width: f32, height: f32) -> Vec<Segment> {
    let r = radius.min(width / 2.0).min(height / 2.0);
    if r.is_nan() || r < 0.01 {
        return rectangle(width, height);
    }
    let k = r * (1.0 - ROUND);
    let at = |x, y| At { x, y };
    let (w, h) = (width, height);
    vec![
        Segment::Move(at(r, 0.0)),
        Segment::Line(at(w - r, 0.0)),
        Segment::Curve(at(w - k, 0.0), at(w, k), at(w, r)),
        Segment::Line(at(w, h - r)),
        Segment::Curve(at(w, h - k), at(w - k, h), at(w - r, h)),
        Segment::Line(at(r, h)),
        Segment::Curve(at(k, h), at(0.0, h - k), at(0.0, h - r)),
        Segment::Line(at(0.0, r)),
        Segment::Curve(at(0.0, k), at(k, 0.0), at(r, 0.0)),
        Segment::Close,
    ]
}

/// A regular polygon, point up, stretched to its box.
pub fn polygon(sides: f32, width: f32, height: f32) -> Vec<Segment> {
    let sides = sides.round().clamp(3.0, 100.0) as usize;
    around(sides, 1.0, width, height)
}

/// Points on an ellipse; those between at `inner` of the way out.
fn around(count: usize, inner: f32, width: f32, height: f32) -> Vec<Segment> {
    let mut points = Vec::new();
    let step = std::f32::consts::TAU / count as f32;
    for index in 0..count {
        let angle = index as f32 * step;
        points.push((angle.sin(), -angle.cos()));
        if inner < 1.0 {
            let angle = angle + step / 2.0;
            points.push((angle.sin() * inner, -angle.cos() * inner));
        }
    }
    let low = |value: fn(&(f32, f32)) -> f32| points.iter().map(value).fold(f32::MAX, f32::min);
    let high = |value: fn(&(f32, f32)) -> f32| points.iter().map(value).fold(f32::MIN, f32::max);
    let (left, right) = (low(|p| p.0), high(|p| p.0));
    let (top, bottom) = (low(|p| p.1), high(|p| p.1));
    let placed: Vec<(f32, f32)> = points
        .iter()
        .map(|(x, y)| {
            (
                (x - left) / (right - left) * width,
                (y - top) / (bottom - top) * height,
            )
        })
        .collect();
    closed(&placed)
}

pub fn chevron(depth: f32, width: f32, height: f32) -> Vec<Segment> {
    let d = depth.clamp(0.0, width);
    let middle = height / 2.0;
    closed(&[
        (0.0, 0.0),
        (width - d, 0.0),
        (width, middle),
        (width - d, height),
        (0.0, height),
        (d, middle),
    ])
}

/// Shapes with one handle at `at`, in a shape of size `natural`.
pub fn by_point(
    kind: Point,
    at: At,
    natural: (f32, f32),
    width: f32,
    height: f32,
) -> Vec<Segment> {
    let across = if natural.0 > 0.0 {
        width / natural.0
    } else {
        1.0
    };
    // The head's length, and how far in the shaft is as a share of half.
    let head = (at.x * across).clamp(0.0, width);
    let inset = at.y.clamp(0.0, 1.0) * height / 2.0;
    let (w, h, middle) = (width, height, height / 2.0);
    match kind {
        Point::Star => around(
            at.x.round().clamp(3.0, 100.0) as usize,
            at.y.clamp(0.0, 0.999),
            width,
            height,
        ),
        Point::Plus => {
            let share = if at.x > 0.0 && at.x < 0.5 { at.x } else { 0.33 };
            let (x, y) = (width * share, height * share);
            closed(&[
                (x, 0.0),
                (w - x, 0.0),
                (w - x, y),
                (w, y),
                (w, h - y),
                (w - x, h - y),
                (w - x, h),
                (x, h),
                (x, h - y),
                (0.0, h - y),
                (0.0, y),
                (x, y),
            ])
        }
        Point::RightArrow | Point::LeftArrow => {
            let mut path = closed(&[
                (0.0, inset),
                (w - head, inset),
                (w - head, 0.0),
                (w, middle),
                (w - head, h),
                (w - head, h - inset),
                (0.0, h - inset),
            ]);
            if kind == Point::LeftArrow {
                map(&mut path, |p| At { x: w - p.x, y: p.y });
            }
            path
        }
        Point::DoubleArrow => {
            let head = head.min(w / 2.0);
            closed(&[
                (0.0, middle),
                (head, 0.0),
                (head, inset),
                (w - head, inset),
                (w - head, 0.0),
                (w, middle),
                (w - head, h),
                (w - head, h - inset),
                (head, h - inset),
                (head, h),
            ])
        }
    }
}

/// A rounded box with a tail to `tip`, which may lie outside of it.
pub fn callout(
    natural: (f32, f32),
    tip: At,
    tail: f32,
    corner: f32,
    width: f32,
    height: f32,
) -> Vec<Segment> {
    let by = |from: f32, to: f32| if from > 0.0 { to / from } else { 1.0 };
    let (x, y) = (by(natural.0, width), by(natural.1, height));
    let tip = At {
        x: tip.x * x,
        y: tip.y * y,
    };
    let mut path = rounded(corner * x.min(y), width, height);
    let middle = At {
        x: width / 2.0,
        y: height / 2.0,
    };
    let (dx, dy) = (tip.x - middle.x, tip.y - middle.y);
    let length = dx.hypot(dy);
    if length > 1.0 {
        let half = (tail / 2.0).clamp(2.0, width.min(height) / 2.0);
        let (nx, ny) = (-dy / length * half, dx / length * half);
        path.extend(closed(&[
            (middle.x + nx, middle.y + ny),
            (middle.x - nx, middle.y - ny),
            (tip.x, tip.y),
        ]));
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_fill_their_box() {
        for path in [
            polygon(5.0, 80.0, 40.0),
            rounded(90.0, 80.0, 40.0),
            chevron(10.0, 80.0, 40.0),
            by_point(Point::Star, At { x: 5.0, y: 0.4 }, (1.0, 1.0), 80.0, 40.0),
            fit(rectangle(10.0, 200.0), 80.0, 40.0),
        ] {
            let fitted = fit(path.clone(), 80.0, 40.0);
            assert_eq!(path, fitted);
            assert!(matches!(path.last(), Some(Segment::Close)));
        }
    }
}
